//! An EPUB stays in its document tab. Reading records are keyed by the original book's digest.
use super::*;
mod pages;
mod pagination;
mod palette;
use pagination::{Layout, Pagination, spread_start};
use palette::Palette;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use titora_core::{ebook::Book, formats::Projection};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Contents,
    Search,
    Appearance,
    Bookmarks,
    Quote,
}
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Record {
    path: PathBuf,
    chapter: String,
    percent: usize,
    row: usize,
    offset: usize,
    layout: Layout,
    cover_alone: bool,
    right_to_left: bool,
    bookmark_offsets: BTreeMap<usize, usize>,
    size: u8,
    leading: u8,
    width: u16,
    #[serde(skip_serializing)]
    paper: bool, // Legacy warm-paper setting.
    palette: Palette,
    bookmarks: BTreeMap<usize, String>,
    highlights: Vec<usize>,
}
impl Default for Record {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            chapter: String::new(),
            percent: 0,
            row: 0,
            offset: 0,
            layout: Layout::Auto,
            cover_alone: true,
            right_to_left: false,
            bookmark_offsets: Default::default(),
            size: 19,
            leading: 165,
            width: 660,
            paper: false,
            palette: Palette::System,
            bookmarks: Default::default(),
            highlights: vec![],
        }
    }
}
#[derive(Clone, Copy)]
struct Selection {
    anchor: (usize, usize),
    end: (usize, usize),
}
impl Selection {
    fn slice(self, row: usize, len: usize) -> Option<std::ops::Range<usize>> {
        let (a, b) = (self.anchor.min(self.end), self.anchor.max(self.end));
        if row < a.0 || row > b.0 || a == b {
            return None;
        }
        let start = if row == a.0 { a.1.min(len) } else { 0 };
        let end = if row == b.0 { b.1.min(len) } else { len };
        Some(start..end)
    }
    fn text(self, book: &Book) -> Option<String> {
        if self.anchor == self.end {
            return None;
        }
        let first = self.anchor.0.min(self.end.0);
        let last = self.anchor.0.max(self.end.0);
        Some(
            (first..=last)
                .filter_map(|i| {
                    let t = &book.rows[i].text;
                    t.get(self.slice(i, t.len())?)
                })
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }
}
pub(super) struct Reader {
    pub(super) immersive: bool,
    pub(super) budget: u64,
    top_hover: bool,
    bottom_hover: bool,
    keyboard_tools: bool,
    tools_focus: FocusHandle,
    text_starts: Vec<u64>,
    selection: Option<Selection>,
    model: Arc<Book>,
    file: PathBuf,
    record: Record,
    saved: PathBuf,
    scroll: ListState,
    pub(super) focus: FocusHandle,
    panel: Option<Panel>,
    history: Vec<(usize, usize)>,
    chosen: Option<usize>,
    field: Entity<InputState>,
    quote: Entity<InputState>,
    workspace: WeakEntity<Workspace>,
    targets: Vec<PathBuf>,
    results: Arc<Vec<(String, usize)>>,
    search: Option<Task<()>>,
    message: String,
    viewport: Size<Pixels>,
    pagination: Option<Pagination>,
    page_requests: HashMap<usize, Task<()>>,
    page_images: HashMap<usize, (Arc<Image>, f32)>,
    images: HashMap<String, (Arc<Image>, u64)>,
    image_order: std::collections::VecDeque<String>,
    image_requests: HashMap<String, Task<()>>,
    missing_images: std::collections::HashSet<String>,
    pending: Option<Task<()>>,
    _input: Subscription,
}
impl Reader {
    fn release_surfaces(&mut self, c: &mut App) {
        self.page_requests.clear();
        self.image_requests.clear();
        self.image_order.clear();
        for (_, (image, _)) in self.page_images.drain() {
            image.remove_asset(c);
        }
        for (_, (image, _)) in self.images.drain() {
            image.remove_asset(c);
        }
    }
    pub(super) fn set_budget(&mut self, bytes: u64, c: &mut Context<Self>) {
        if bytes < self.budget {
            self.release_surfaces(c);
        }
        if bytes == 0 {
            self.pagination = None;
        }
        self.budget = bytes;
    }
    pub(super) fn for_file(
        doc: &WorkspaceFile,
        data: &Path,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> Option<Entity<Self>> {
        let WorkspaceFile::Text(d) = doc else {
            return None;
        };
        let Projection::Book(model) = d.projection()?.as_ref() else {
            return None;
        };
        Some(Self::new(d.path().to_owned(), model.clone(), data, w, c))
    }
    fn new(
        file: PathBuf,
        model: Arc<Book>,
        data: &Path,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> Entity<Self> {
        let owner = c.weak_entity();
        let saved = data
            .join("reading")
            .join(format!("{}.json", model.fingerprint));
        c.new(move |c: &mut Context<Self>| {
            let mut record: Record = fs::File::open(&saved)
                .ok()
                .and_then(|f| serde_json::from_reader(io::BufReader::new(f)).ok())
                .unwrap_or_else(|| Record {
                    row: model.start,
                    ..Default::default()
                });
            if record.paper {
                record.palette = Palette::Ivory;
                record.paper = false;
            }
            record.row = record.row.min(model.rows.len() - 1);
            record.size = record.size.clamp(14, 32);
            record.width = record.width.clamp(440, 900);
            record.leading = record.leading.clamp(135, 200);
            let scroll = ListState::new(model.rows.len(), ListAlignment::Top, px(3072.));
            scroll.scroll_to(ListOffset {
                item_ix: record.row,
                offset_in_item: px(0.),
            });
            let view = c.weak_entity();
            scroll.set_scroll_handler(move |_, _, cx| {
                let view = view.clone();
                cx.defer(move |cx| {
                    let _ = view.update(cx, |s, c| {
                        if !s.scrolling() {
                            return;
                        }
                        let row = s
                            .scroll
                            .logical_scroll_top()
                            .item_ix
                            .min(s.model.rows.len() - 1);
                        if s.record.row != row {
                            s.record.row = row;
                            s.record.offset = 0;
                            s.schedule(c);
                        }
                        c.notify();
                    });
                });
            });
            let field = c.new(|c| InputState::new(w, c));
            let quote = c.new(|c| InputState::new(w, c).multi_line(true));
            let subscription = c.subscribe_in(&field, w, |s, field, e, w, c| {
                if s.panel == Some(Panel::Search) {
                    if matches!(e, InputEvent::Change) {
                        let query = field.read(c).value().trim().to_lowercase();
                        s.search = None;
                        s.results = Arc::default();
                        if !query.is_empty() {
                            let model = s.model.clone();
                            let lifetime = Arc::new(());
                            let cancelled = Arc::downgrade(&lifetime);
                            let executor = c.background_executor().clone();
                            s.search = Some(c.spawn(async move |view, c| {
                                let _lifetime = lifetime;
                                executor.timer(Duration::from_millis(120)).await;
                                let hits = executor
                                    .spawn(async move {
                                        let mut hits = Vec::new();
                                        for (row, p) in model.rows.iter().enumerate() {
                                            if row % 64 == 0 && cancelled.strong_count() == 0 {
                                                break;
                                            }
                                            let folded = p.text.to_lowercase();
                                            if let Some(pos) = folded.find(&query) {
                                                let chars = folded[..pos]
                                                    .chars()
                                                    .count()
                                                    .saturating_sub(18);
                                                let excerpt: String =
                                                    p.text.chars().skip(chars).take(85).collect();
                                                hits.push((
                                                    format!("{} · {}", model.chapter(row), excerpt),
                                                    row,
                                                ));
                                            }
                                        }
                                        Arc::new(hits)
                                    })
                                    .await;
                                let _ = view.update(c, |s, c| {
                                    s.results = hits;
                                    c.notify();
                                });
                            }));
                        }
                        c.notify();
                    }
                    if matches!(e, InputEvent::PressEnter { .. })
                        && let Some(row) = s.results.first().map(|(_, row)| *row)
                    {
                        let offset = s.search_offset(row, c);
                        s.jump_to(row, offset, true, w, c);
                    }
                }
            });
            c.on_release(|s, c| {
                s.release_surfaces(c);
                if s.pending.is_some() {
                    let _ = s.save();
                }
            })
            .detach();
            let mut text_starts = vec![0u64];
            for p in &model.rows {
                text_starts.push(text_starts.last().unwrap() + p.text.len().max(1) as u64);
            }
            let mut reader = Self {
                immersive: true,
                budget: 96 << 20,
                top_hover: false,
                bottom_hover: false,
                keyboard_tools: false,
                tools_focus: c.focus_handle(),
                text_starts,
                model,
                file,
                record,
                saved,
                scroll,
                focus: c.focus_handle(),
                panel: None,
                history: vec![],
                chosen: None,
                selection: None,
                field,
                quote,
                workspace: owner,
                targets: vec![],
                results: Arc::default(),
                search: None,
                message: String::new(),
                viewport: Size::default(),
                pagination: None,
                page_requests: HashMap::new(),
                page_images: HashMap::new(),
                images: HashMap::new(),
                image_order: Default::default(),
                image_requests: Default::default(),
                missing_images: Default::default(),
                pending: None,
                _input: subscription,
            };
            reader.schedule(c);
            reader
        })
    }
    pub(super) fn moved(&mut self, old: &Path, new: &Path, c: &mut Context<Self>) {
        if let Ok(relative) = self.file.strip_prefix(old) {
            self.file = if relative.as_os_str().is_empty() {
                new.to_owned()
            } else {
                new.join(relative)
            };
            self.schedule(c);
        }
    }
    pub(super) fn title(&self) -> &str {
        &self.model.title
    }
    pub(super) fn locate_file(data: &Path, path: &Path, fragment: &str) -> PathBuf {
        if path.is_file() {
            return path.canonicalize().unwrap_or_else(|_| path.to_owned());
        }
        if let Some(digest) = fragment
            .strip_prefix("titora-book-")
            .and_then(|s| s.split_once('-'))
            .map(|(d, _)| d)
            && digest.len() == 64
            && digest.bytes().all(|b| b.is_ascii_hexdigit())
            && let Ok(f) = fs::File::open(data.join("reading").join(format!("{digest}.json")))
            && let Ok(r) = serde_json::from_reader::<_, Record>(f)
            && r.path.is_file()
        {
            return r.path;
        }
        path.to_owned()
    }
    pub(super) fn summaries(data: &Path, paths: &[PathBuf]) -> HashMap<PathBuf, String> {
        let mut result = HashMap::new();
        if !paths.iter().any(|p| {
            titora_core::is_plain_text(p)
                || titora_core::formats::resolve(p).is_some_and(|f| f.is_ebook())
        }) {
            return result;
        }
        if let Ok(files) = fs::read_dir(data.join("reading")) {
            for file in files
                .flatten()
                .filter(|f| f.path().extension().is_some_and(|ext| ext == "json"))
            {
                if let Ok(f) = fs::File::open(file.path())
                    && let Ok(r) = serde_json::from_reader::<_, Record>(f)
                    && paths.contains(&r.path)
                {
                    result.insert(r.path, format!("{} · {}%", r.chapter, r.percent));
                }
            }
        }
        result
    }
    fn search_offset(&self, row: usize, cx: &App) -> usize {
        let query = self.field.read(cx).value().trim().to_lowercase();
        let paragraph = &self.model.rows[row];
        let folded = paragraph.text.to_lowercase();
        let Some(hit) = folded.find(&query) else {
            return 0;
        };
        // Case folding can change the byte length of earlier characters.
        let mut folded_byte = 0;
        for (byte, ch) in paragraph.text.char_indices() {
            if folded_byte >= hit {
                return byte + usize::from(paragraph.image.is_some());
            }
            folded_byte += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
        }
        0
    }

    fn percent(&self) -> usize {
        if self.model.fixed_pages() {
            return 100 * (self.record.row + 1) / self.model.rows.len();
        }
        let row = self.record.row;
        let p = &self.model.rows[row];
        let byte = self
            .record
            .offset
            .saturating_sub(usize::from(p.image.is_some()))
            .min(p.text.len());
        ((self.text_starts[row] + byte as u64) * 100 / self.text_starts.last().unwrap()) as usize
    }

    fn save(&mut self) -> io::Result<()> {
        self.record.path = self.file.clone();
        self.record.chapter = self.model.chapter(self.record.row).to_owned();
        self.record.percent = self.percent();
        let dir = self.saved.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut f = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(f.as_file_mut(), &self.record)?;
        f.persist(&self.saved)?;
        Ok(())
    }
    fn schedule(&mut self, c: &mut Context<Self>) {
        let timer = c.background_executor().timer(Duration::from_millis(250));
        self.pending = Some(c.spawn(async move |view, c| {
            timer.await;
            let _ = view.update(c, |s, c| {
                if let Err(e) = s.save() {
                    s.message = e.to_string();
                    c.notify();
                }
            });
        }));
    }
    pub(super) fn jump(&mut self, row: usize, push: bool, w: &mut Window, c: &mut Context<Self>) {
        self.jump_to(row, 0, push, w, c);
    }
    fn jump_to(
        &mut self,
        row: usize,
        offset: usize,
        push: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if row >= self.model.rows.len() {
            return;
        }
        if push && (self.record.row, self.record.offset) != (row, offset) {
            if self.history.len() == 80 {
                self.history.remove(0);
            }
            self.history.push((self.record.row, self.record.offset));
        }
        self.panel = None;
        self.chosen = Some(row);
        self.selection = None;
        self.message.clear();
        self.record.row = row;
        self.record.offset = offset;
        self.scroll.scroll_to(ListOffset {
            item_ix: row,
            offset_in_item: px(0.),
        });
        self.focus.focus(w);
        self.schedule(c);
        c.notify();
    }
    fn turn_page(&mut self, direction: i32, w: &mut Window, c: &mut Context<Self>) {
        if !self.can_turn(direction) {
            return;
        }
        self.focus.focus(w);
        self.panel = None;
        self.selection = None;
        self.chosen = None;
        if !self.scrolling() {
            self.turn_spread(direction, w, c);
        } else {
            let height = self.scroll.viewport_bounds().size.height;
            let line = px(f32::from(self.record.size) * f32::from(self.record.leading) / 100.);
            let distance = (height - line).max(height * 0.5);
            let remaining = self
                .scroll
                .bounds_for_item(self.model.rows.len() - 1)
                .map(|last| (last.bottom() - self.scroll.viewport_bounds().bottom()).max(px(0.)));
            let step = if direction > 0 {
                remaining.map_or(distance, |end| distance.min(end))
            } else {
                -distance
            };
            self.scroll.scroll_by(step);
            self.record.row = self
                .scroll
                .logical_scroll_top()
                .item_ix
                .min(self.model.rows.len() - 1);
            self.schedule(c);
            c.notify();
        }
    }

    fn show_tools(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.keyboard_tools = true;
        let focus = self.tools_focus.clone();
        w.on_next_frame(move |w, _| focus.focus(w));
        c.notify();
    }

    fn toggle_workspace(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.immersive = !self.immersive;
        self.panel = None;
        self.keyboard_tools = false;
        self.top_hover = false;
        self.bottom_hover = false;
        self.focus.focus(w);
        let owner = self.workspace.clone();
        w.defer(c, move |_, c| {
            let _ = owner.update(c, |_, c| c.notify());
        });
        c.notify();
    }

    fn panel(&mut self, p: Panel, w: &mut Window, c: &mut Context<Self>) {
        self.panel = if self.panel == Some(p) { None } else { Some(p) };
        if self.panel == Some(Panel::Search) || self.panel == Some(Panel::Bookmarks) {
            self.field.update(c, |f, c| {
                f.set_value("", w, c);
                f.focus(w, c);
            });
            self.results = Arc::default();
            self.search = None;
        } else {
            self.focus.focus(w);
        }
        c.notify();
    }
    fn button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        c: &Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let (paper, ink) = self.record.palette.colors(c);
        self.paper_button(id, label.into(), paper, ink, c, act)
    }

    fn paper_button(
        &self,
        id: impl Into<ElementId>,
        label: SharedString,
        paper: Hsla,
        ink: Hsla,
        c: &Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let face = controls::button_base(id, label)
            .cursor_pointer()
            .border_color(paper)
            .bg(paper)
            .text_color(ink)
            .hover(move |s| s.bg(paper.blend(ink.opacity(0.08))).text_color(ink))
            .active(move |s| s.bg(paper.blend(ink.opacity(0.13))).text_color(ink));
        controls::activate(face, c, act)
            .focus(move |s| s.border_color(ink).bg(paper).text_color(ink))
            .key_context("TitoraCommand")
    }

    fn page_button(&self, direction: i32, c: &Context<Self>) -> Stateful<Div> {
        let (id, label) = if direction < 0 {
            ("reader-previous-page", ui_format!("‹ 上一页", "‹ Previous"))
        } else {
            ("reader-next-page", ui_format!("下一页 ›", "Next ›"))
        };
        if self.can_turn(direction) {
            self.button(id, label, c, move |s, w, c| s.turn_page(direction, w, c))
        } else {
            let (paper, ink) = self.record.palette.colors(c);
            controls::face(id, label, Tone::Quiet, false, c)
                .bg(paper)
                .border_color(paper)
                .text_color(paper.blend(ink.opacity(0.45)))
        }
    }
    fn start_quote(&mut self, row: usize, w: &mut Window, c: &mut Context<Self>) {
        self.chosen = Some(row);
        self.panel = Some(Panel::Quote);
        let text = self
            .selection
            .and_then(|sel| sel.text(&self.model))
            .unwrap_or_else(|| self.model.rows[row].text.clone());
        self.quote.update(c, |f, c| {
            f.set_value(text.clone(), w, c);
            f.select_source_range(0..text.len(), w, c);
        });
        self.targets = self
            .workspace
            .upgrade()
            .map(|s| {
                s.read(c)
                    .tabs
                    .iter()
                    .filter(|t| matches!(t.doc, WorkspaceFile::Markdown(_)))
                    .map(|t| t.doc.path().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        c.notify();
    }
    fn excerpt(&mut self, target: Option<PathBuf>, w: &mut Window, c: &mut Context<Self>) {
        let Some(row) = self.chosen else { return };
        let input = self.quote.read(c);
        let range = input.source_selection();
        let selected = input.text().slice(range).to_string();
        let content = input.value();
        let quote = if selected.is_empty() {
            content.as_str()
        } else {
            selected.as_str()
        };
        let Some(owner) = self.workspace.upgrade() else {
            return;
        };
        let file = owner
            .read(c)
            .tabs
            .iter()
            .find(|t| {
                t.book
                    .as_ref()
                    .is_some_and(|b| b.entity_id() == c.entity_id())
            })
            .map(|t| t.doc.path().to_owned())
            .unwrap_or_else(|| self.file.clone());
        let Ok(mut url) = url::Url::from_file_path(&file) else {
            return;
        };
        let hint: String = quote.chars().take(160).collect();
        let offset = self
            .selection
            .map(|sel| sel.anchor.min(sel.end))
            .filter(|(i, _)| *i == row)
            .map_or(0, |(_, byte)| byte);
        let context = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("byte", &offset.to_string())
            .append_pair("text", &hint)
            .finish();
        url.set_fragment(Some(&format!(
            "titora-book-{}-{row}&{context}",
            self.model.fingerprint
        )));
        let label =
            format!("{} · {}", self.model.title, self.model.chapter(row)).replace(['[', ']'], "");
        let markup = format!(
            "\n\n> {}\n\n[{label}](<{url}>)\n",
            quote.replace('\n', "\n> ")
        );
        let result = owner.update(c, |s, c| -> io::Result<()> {
            let path = match target {
                Some(p) => p,
                None => {
                    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
                    let mut i = 1;
                    loop {
                        let suffix = if i == 1 {
                            String::new()
                        } else {
                            format!(" {i}")
                        };
                        let note = ui_format!("读书笔记", "Reading notes");
                        let p = file.with_file_name(format!("{stem} - {note}{suffix}.md"));
                        match WorkspaceFile::create(&p) {
                            Ok(()) => break p,
                            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => i += 1,
                            Err(e) => return Err(e),
                        }
                    }
                }
            };
            s.open(path.clone(), w, c);
            let tab = s
                .active
                .and_then(|i| s.tabs.get_mut(i))
                .filter(|t| t.doc.path() == path && matches!(t.doc, WorkspaceFile::Markdown(_)))
                .ok_or_else(|| {
                    io::Error::other(ui_format!("无法打开笔记", "Could not open note"))
                })?;
            tab.temporary = false;
            let applied = tab.editor.update(c, |f, c| {
                let end = f.text().len();
                let caret = markup.len();
                f.apply_source_edit(end..end, &markup, caret..caret, w, c)
            });
            if !applied {
                return Err(io::Error::other(ui_format!(
                    "请先完成当前输入",
                    "Finish composing text first"
                )));
            }
            Ok(())
        });
        match result {
            Ok(()) => self.panel = None,
            Err(e) => self.message = e.to_string(),
        }
        c.notify();
    }
    pub(super) fn follow(&mut self, fragment: &str, w: &mut Window, c: &mut Context<Self>) {
        let (anchor, context) = fragment.split_once('&').unwrap_or((fragment, ""));
        if let Some((digest, row)) = anchor
            .strip_prefix("titora-book-")
            .and_then(|v| v.rsplit_once('-'))
            && digest == self.model.fingerprint
            && let Ok(i) = row.parse::<usize>()
            && i < self.model.rows.len()
        {
            let p = &self.model.rows[i];
            let byte = url::form_urlencoded::parse(context.as_bytes())
                .find(|(key, _)| key == "byte")
                .and_then(|(_, v)| v.parse::<usize>().ok())
                .filter(|&byte| p.text.is_char_boundary(byte))
                .or_else(|| {
                    url::form_urlencoded::parse(context.as_bytes())
                        .find(|(k, _)| k == "text")
                        .and_then(|(_, v)| p.text.find(v.as_ref()))
                })
                .unwrap_or(0);
            self.jump_to(i, byte + usize::from(p.image.is_some()), true, w, c);
            return;
        }
        if let Some((_, text)) = url::form_urlencoded::parse(context.as_bytes())
            .find(|(k, v)| k == "text" && !v.is_empty())
        {
            let mut hits = self
                .model
                .rows
                .iter()
                .enumerate()
                .filter(|(_, p)| p.text.contains(text.as_ref()));
            if let Some((i, _)) = hits.next()
                && hits.next().is_none()
            {
                let p = &self.model.rows[i];
                let byte = p.text.find(text.as_ref()).unwrap_or(0);
                self.jump_to(i, byte + usize::from(p.image.is_some()), true, w, c);
                return;
            }
        }
        self.message = ui_format!(
            "原书版本已变化，请用摘录文字重新查找",
            "Book edition changed. Search for the quoted text."
        );
        c.notify();
    }
}
impl Render for Reader {
    fn render(&mut self, w: &mut Window, c: &mut Context<Self>) -> impl IntoElement {
        let (paper_color, ink) = self.record.palette.colors(c);
        let mut bar = div()
            .id("book-toolbar")
            .h(px(38.))
            .w_full()
            .overflow_x_scroll()
            .flex_shrink_0()
            .justify_center()
            .bg(paper_color)
            .text_color(ink)
            .flex()
            .items_center()
            .px_2()
            .gap_1();
        let standalone = self.workspace.upgrade().is_some_and(|owner| {
            let ws = owner.read(c);
            ws.edit_groups.is_none() && ws.pinned.is_none_or(|peer| Some(peer) == ws.active)
        });
        if standalone {
            let label = if self.immersive {
                ui_format!("工作区", "Workspace")
            } else {
                ui_format!("专注阅读", "Focus reading")
            };
            bar = bar.child(
                self.button("book-workspace", label, c, Self::toggle_workspace)
                    .track_focus(&self.tools_focus),
            );
        }
        if !self.history.is_empty() {
            bar =
                bar.child(
                    self.button("book-back", ui_format!("返回", "Back"), c, |s, w, c| {
                        if let Some((i, offset)) = s.history.pop() {
                            s.jump_to(i, offset, false, w, c);
                        }
                    }),
                );
        }
        for (id, title, panel) in [
            ("book-toc", ui_format!("章节", "Chapters"), Panel::Contents),
            ("book-search", ui_format!("查找", "Find"), Panel::Search),
            ("book-aa", "Aa".into(), Panel::Appearance),
            (
                "book-marks",
                ui_format!("书签", "Bookmarks"),
                Panel::Bookmarks,
            ),
        ] {
            if self.model.fixed_pages() && panel == Panel::Search {
                continue;
            }
            bar = bar.child(
                self.button(id, title, c, move |s, w, c| s.panel(panel, w, c))
                    .when(!standalone && panel == Panel::Contents, |v| {
                        v.track_focus(&self.tools_focus)
                    }),
            );
        }
        if !self.model.fixed_pages()
            && let Some(i) = self.chosen
            && !self.model.rows[i].text.is_empty()
        {
            bar = bar.child(self.button(
                "book-quote",
                ui_format!("摘录", "Excerpt"),
                c,
                move |s, w, c| s.start_quote(i, w, c),
            ));
        }
        let root = div()
            .relative()
            .id("epub-reader")
            .track_focus(&self.focus)
            .key_context("TitoraBook")
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .on_action(c.listener(|s, _: &crate::BookControls, w, c| s.show_tools(w, c)))
            .on_action(c.listener(|s, _: &crate::LeaveBookControls, w, c| {
                if s.panel.take().is_some() || s.keyboard_tools {
                    s.keyboard_tools = false;
                    s.focus.focus(w);
                    c.notify();
                } else if s.immersive {
                    s.toggle_workspace(w, c);
                }
            }))
            .on_action(c.listener(|s, _: &crate::FindInBook, w, c| {
                if !s.model.fixed_pages() {
                    s.panel = None;
                    s.panel(Panel::Search, w, c);
                }
            }))
            .on_key_down(c.listener(|s, e: &KeyDownEvent, w, c| {
                if (e.keystroke.key == "tab" || e.keystroke.key == "f6") && s.focus.is_focused(w) {
                    s.show_tools(w, c);
                    w.prevent_default();
                    c.stop_propagation();
                    c.notify();
                    return;
                }
                if !s.focus.is_focused(w) {
                    return;
                }
                if (e.keystroke.modifiers.platform || e.keystroke.modifiers.control)
                    && e.keystroke.key == "c"
                    && let Some(text) = s.selection.and_then(|sel| sel.text(&s.model))
                {
                    c.write_to_clipboard(ClipboardItem::new_string(text));
                    return;
                }
                if e.keystroke.modifiers.platform
                    || e.keystroke.modifiers.control
                    || e.keystroke.modifiers.alt
                {
                    return;
                }
                match e.keystroke.key.as_str() {
                    "left" if s.rtl() => return s.turn_page(1, w, c),
                    "right" if s.rtl() => return s.turn_page(-1, w, c),
                    "left" | "pageup" => return s.turn_page(-1, w, c),
                    "right" | "pagedown" => return s.turn_page(1, w, c),
                    "space" => {
                        return s.turn_page(if e.keystroke.modifiers.shift { -1 } else { 1 }, w, c);
                    }
                    "up" | "down" if !s.scrolling() => {
                        return s.turn_page(if e.keystroke.key == "up" { -1 } else { 1 }, w, c);
                    }
                    "up" | "down" => {}
                    _ => return,
                }
                let direction = if e.keystroke.key == "down" { 1. } else { -1. };
                let line = px(f32::from(s.record.size) * f32::from(s.record.leading) / 100.);
                s.scroll.scroll_by(line * direction);
                s.record.row = s
                    .scroll
                    .logical_scroll_top()
                    .item_ix
                    .min(s.model.rows.len() - 1);
                s.schedule(c);
                c.notify();
            }));
        let mut panel = div()
            .id("epub-controls")
            .occlude()
            .w(px(480.))
            .max_w_full()
            .bg(paper_color)
            .text_color(ink)
            .shadow_md()
            .rounded_md()
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_1()
            .max_h(px(240.))
            .overflow_y_scroll();
        match self.panel {
            Some(Panel::Appearance) => {
                panel = panel
                    .child(self.layout_choices(c))
                    .child(Palette::choices(self, c));
                let mut choices = div().flex().items_center().flex_wrap().gap_1();
                for (id, label) in [
                    ("smaller", "A−".to_owned()),
                    ("larger", "A+".to_owned()),
                    (
                        "spacing",
                        ui_format!("行距 {}%", "Spacing {}%", self.record.leading),
                    ),
                    (
                        "width",
                        ui_format!("行宽 {}", "Width {}", self.record.width),
                    ),
                ] {
                    if self.model.fixed_pages() {
                        break;
                    }
                    choices = choices.child(self.button(id, label, c, move |s, _, c| {
                        match id {
                            "larger" => s.record.size = (s.record.size + 2).min(32),
                            "smaller" => s.record.size = s.record.size.saturating_sub(2).max(14),
                            "spacing" => {
                                s.record.leading = match s.record.leading {
                                    165 => 195,
                                    195 => 140,
                                    _ => 165,
                                }
                            }
                            "width" => {
                                s.record.width = match s.record.width {
                                    660 => 820,
                                    820 => 520,
                                    _ => 660,
                                }
                            }
                            _ => unreachable!(),
                        }
                        s.scroll.reset(s.model.rows.len());
                        s.scroll.scroll_to(ListOffset {
                            item_ix: s.record.row,
                            offset_in_item: px(0.),
                        });
                        s.schedule(c);
                        c.notify();
                    }));
                }
                panel = panel.child(choices);
            }
            Some(Panel::Quote) => {
                panel = panel
                    .child(ui_format!("选取要摘录的文字", "Select a passage"))
                    .child(
                        div()
                            .h(px(76.))
                            .child(Input::new(&self.quote).disabled(true).size_full()),
                    );
                let mut dest = div().flex().flex_wrap().gap_1();
                for (i, path) in self.targets.iter().enumerate() {
                    let p = path.clone();
                    dest = dest.child(self.button(
                        ("quote-target", i),
                        name(path),
                        c,
                        move |s, w, c| s.excerpt(Some(p.clone()), w, c),
                    ));
                }
                dest = dest.child(self.button(
                    "new-note",
                    ui_format!("新建读书笔记", "New reading note"),
                    c,
                    |s, w, c| s.excerpt(None, w, c),
                ));
                dest = dest.child(self.button(
                    "highlight",
                    ui_format!("标记此段", "Mark passage"),
                    c,
                    |s, _, c| {
                        if let Some(i) = s.chosen {
                            if s.record.highlights.contains(&i) {
                                s.record.highlights.retain(|v| *v != i);
                            } else {
                                s.record.highlights.push(i);
                            }
                            s.schedule(c);
                        }
                        s.panel = None;
                        c.notify();
                    },
                ));
                panel = panel.child(dest);
            }
            Some(mode) => {
                let current_chapter = self
                    .model
                    .contents
                    .partition_point(|(_, start)| *start <= self.record.row)
                    .checked_sub(1);
                let bookmark_count = self.record.bookmarks.len();
                let entries: Arc<Vec<(String, usize)>> = match mode {
                    Panel::Contents => self
                        .model
                        .contents
                        .iter()
                        .map(|(label, row)| {
                            (
                                format!(
                                    "{}{}",
                                    "　".repeat(
                                        self.model.depths.get(row).copied().unwrap_or(0).min(6)
                                    ),
                                    label
                                ),
                                *row,
                            )
                        })
                        .collect::<Vec<_>>()
                        .into(),
                    Panel::Bookmarks => {
                        panel = panel.child(
                            div()
                                .flex()
                                .items_center()
                                .child(Input::new(&self.field))
                                .child(self.button(
                                    "save-mark",
                                    ui_format!("添加书签", "Add bookmark"),
                                    c,
                                    |s, _, c| {
                                        let row = s.chosen.unwrap_or(s.record.row);
                                        let label = s.field.read(c).value();
                                        let title = if label.trim().is_empty() {
                                            format!("{} · {}", s.model.chapter(row), row + 1)
                                        } else {
                                            label.to_string()
                                        };
                                        s.record.bookmark_offsets.insert(
                                            row,
                                            if row == s.record.row {
                                                s.record.offset
                                            } else {
                                                0
                                            },
                                        );
                                        s.record.bookmarks.insert(row, title);
                                        s.schedule(c);
                                        c.notify();
                                    },
                                )),
                        );
                        self.record
                            .bookmarks
                            .iter()
                            .map(|(row, label)| (label.clone(), *row))
                            .chain(self.record.highlights.iter().filter_map(|&r| {
                                self.model
                                    .rows
                                    .get(r)
                                    .map(|p| (p.text.chars().take(60).collect(), r))
                            }))
                            .collect::<Vec<_>>()
                            .into()
                    }
                    _ => {
                        panel = panel.child(Input::new(&self.field));
                        let n = self.results.len();
                        if !self.field.read(c).value().is_empty() {
                            panel = panel.child(ui_format!("匹配 {n} 段", "{n} matching passages"));
                        }
                        self.results.clone()
                    }
                };
                let n = entries.len();
                if n > 0 {
                    let owner = c.weak_entity();
                    panel = panel.child(
                        uniform_list("book-navigation-list", n, move |range, _, cx| {
                            range
                                .map(|j| {
                                    let (label, row) = &entries[j];
                                    let row = *row;
                                    let offset = if mode == Panel::Bookmarks && j < bookmark_count {
                                        owner
                                            .read_with(cx, |s, _| {
                                                s.record
                                                    .bookmark_offsets
                                                    .get(&row)
                                                    .copied()
                                                    .unwrap_or(0)
                                            })
                                            .unwrap_or(0)
                                    } else if mode == Panel::Search {
                                        owner
                                            .read_with(cx, |s, c| s.search_offset(row, c))
                                            .unwrap_or(0)
                                    } else {
                                        0
                                    };
                                    let owner = owner.clone();
                                    let remove = owner.clone();
                                    let keyboard = owner.clone();
                                    let face = controls::face(
                                        ("epub-location", j),
                                        div().w_full().truncate().child(label.clone()),
                                        Tone::Quiet,
                                        true,
                                        cx,
                                    )
                                    .text_color(ink)
                                    .tab_index(0)
                                    .key_context("TitoraCommand")
                                    .h(px(30.))
                                    .flex_1()
                                    .min_w_0()
                                    .justify_start()
                                    .when(
                                        mode == Panel::Contents && Some(j) == current_chapter,
                                        |row| {
                                            row.font_weight(FontWeight::SEMIBOLD)
                                                .text_color(cx.theme().primary)
                                        },
                                    )
                                    .on_action(move |_: &crate::ActivateControl, w, c| {
                                        let _ = keyboard
                                            .update(c, |s, c| s.jump_to(row, offset, true, w, c));
                                    })
                                    .on_click(
                                        move |_, w, c| {
                                            let _ = owner.update(c, |s, c| {
                                                s.jump_to(row, offset, true, w, c)
                                            });
                                        },
                                    );
                                    div().flex().w_full().child(face).when(
                                        mode == Panel::Bookmarks,
                                        |entry| {
                                            entry.child(
                                                div()
                                                    .id(("remove-book-mark", j))
                                                    .px_2()
                                                    .cursor_pointer()
                                                    .child("×")
                                                    .on_click(move |_, _, c| {
                                                        let _ = remove.update(c, |s, c| {
                                                            if j < bookmark_count {
                                                                s.record.bookmarks.remove(&row);
                                                                s.record
                                                                    .bookmark_offsets
                                                                    .remove(&row);
                                                            } else {
                                                                s.record
                                                                    .highlights
                                                                    .retain(|r| *r != row);
                                                            }
                                                            s.schedule(c);
                                                            c.notify();
                                                        });
                                                    }),
                                            )
                                        },
                                    )
                                })
                                .collect()
                        })
                        .h(px(30. * n.min(5) as f32))
                        .w_full(),
                    );
                }
            }
            None => {}
        }

        let owner = c.weak_entity();
        let model = self.model.clone();
        let (size, width, leading) = (
            self.record.size as f32,
            self.record.width as f32,
            self.record.leading as f32,
        );
        let selected = self.chosen;
        let selection = self.selection;
        let marks = self.record.highlights.clone();
        let body = list(self.scroll.clone(), move |i, _, cx| {
            let p = &model.rows[i];
            let v = owner.clone();
            let mut row = div()
                .id(("book-paragraph", i))
                .w_full()
                .max_w(px(width))
                .px_4()
                .py_2()
                .text_size(px(if p.heading { size + 5. } else { size }))
                .line_height(px(size * leading / 100.))
                .when(p.heading, |r| r.font_weight(FontWeight::SEMIBOLD).pt_4())
                .when(marks.contains(&i), |r| {
                    r.bg(paper_color.blend(ink.opacity(0.15)))
                })
                .when(selected == Some(i), |r| {
                    r.bg(paper_color.blend(ink.opacity(0.07)))
                });
            if let Some(key) = &p.image
                && let Ok(Some(image)) = owner.update(cx, |s, c| s.picture(key, c))
            {
                row = row.child(
                    img(image)
                        .w_full()
                        .h(px(240.))
                        .object_fit(ObjectFit::Contain),
                );
            }
            if !p.text.is_empty() {
                row = row.child(Self::selectable(i, 0, &p.text, selection, v, cx));
            }
            for (j, (label, target)) in p.links.iter().enumerate() {
                if let Some(&to) = model.anchors.get(target) {
                    let v = owner.clone();
                    row = row.child(
                        div()
                            .id(("epub-link", j))
                            .cursor_pointer()
                            .underline()
                            .text_color(cx.theme().link)
                            .child(if label.is_empty() {
                                "↗".into()
                            } else {
                                format!("↗ {label}")
                            })
                            .on_click(move |_, w, c| {
                                c.stop_propagation();
                                let _ = v.update(c, |s, c| s.jump(to, true, w, c));
                            }),
                    );
                }
            }
            div()
                .w_full()
                .flex()
                .justify_center()
                .child(row)
                .into_any_element()
        })
        .flex_1()
        .min_h_0()
        .w_full();
        let pos = self.record.row;
        let pct = self.percent();
        let (paper, progress) = if self.scrolling() {
            (
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .bg(paper_color)
                    .text_color(ink)
                    .child(body),
                format!("{} · {pct}%", self.model.chapter(pos)),
            )
        } else {
            self.render_spread(w, c)
        };
        let toolbar_visible = self.top_hover || self.panel.is_some() || self.keyboard_tools;
        let top = div()
            .id("book-top-edge")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .flex()
            .flex_col()
            .items_center()
            .min_h(px(38.))
            .on_hover(c.listener(|s, over, _, c| {
                s.top_hover = *over;
                c.notify();
            }))
            .when(
                cfg!(target_os = "macos") && standalone && self.immersive,
                |v| {
                    v.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(32.))
                            .window_control_area(WindowControlArea::Drag)
                            .id("book-window-drag")
                            .on_click(|e, w, _| {
                                if e.click_count() == 2 {
                                    w.titlebar_double_click();
                                }
                            }),
                    )
                },
            )
            .when(toolbar_visible, |v| v.child(bar))
            .when(self.panel.is_some(), |v| v.child(panel))
            .when(self.panel.is_some(), |v| {
                v.on_mouse_down_out(c.listener(|s, _, _, c| {
                    s.panel = None;
                    s.keyboard_tools = false;
                    c.notify();
                }))
            });
        let footer = div()
            .id("book-bottom-edge")
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(px(36.))
            .on_hover(c.listener(|s, over, _, c| {
                s.bottom_hover = *over;
                c.notify();
            }))
            .when(self.bottom_hover || self.keyboard_tools, |v| {
                v.child(
                    div()
                        .bg(paper_color)
                        .text_color(ink)
                        .h_full()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .child(self.page_button(-1, c))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .flex()
                                .justify_center()
                                .text_sm()
                                .text_color(ink)
                                .child(progress),
                        )
                        .child(self.page_button(1, c)),
                )
            });
        root.bg(paper_color)
            .text_color(ink)
            .pt(px(32.))
            .pb(px(26.))
            .child(paper)
            .child(footer)
            .child(top)
            .when(!self.message.is_empty(), |v| v.child(self.message.clone()))
    }
}

impl Workspace {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub(super) fn toggle_pdf_reader(
        &mut self,
        index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let tab = &mut self.tabs[index];
        let Some(pdf) = &tab.pdf else {
            return;
        };
        if let Some(reader) = tab.book.take() {
            let page = reader.read(c).current_row() + 1;
            pdf.view.update(c, |v, c| v.show_page(page, c));
        } else {
            let view = pdf.view.read(c);
            let page = view.page;
            let path = tab.doc.path().to_owned();
            match Book::from_pdf(view.document.clone()) {
                Ok(model) => {
                    let reader = Reader::new(path, Arc::new(model), &self.data, w, c);
                    if page > 1 {
                        reader.update(c, |r, c| r.jump(page - 1, false, w, c));
                    }
                    tab.book = Some(reader);
                }
                Err(e) => self.status = e.to_string(),
            }
        }
        self.focus_document(w, c);
        c.notify();
    }

    pub(super) fn toggle_text_reader(
        &mut self,
        index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        if !titora_core::is_plain_text(tab.doc.path()) {
            return;
        }
        if tab.book.take().is_none() {
            let path = tab.doc.path().to_owned();
            let value = tab.editor.read(c).value();
            match Book::from_plain_text(&path, &value) {
                Ok(model) => tab.book = Some(Reader::new(path, Arc::new(model), &self.data, w, c)),
                Err(e) => self.status = e.to_string(),
            }
        }
        self.focus_document(w, c);
        c.notify();
    }

    pub(super) fn follow_book_location(
        &mut self,
        path: &Path,
        fragment: &str,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if let Some(i) = self.active
            && self.tabs[i].doc.path() == path
            && titora_core::is_plain_text(path)
            && self.tabs[i].book.is_none()
        {
            self.toggle_text_reader(i, w, c);
        }
        if let Some(tab) = self
            .active
            .and_then(|i| self.tabs.get_mut(i))
            .filter(|t| t.doc.path() == path)
            && let Some(reader) = &tab.book
        {
            tab.format_views = Default::default();
            reader.update(c, |s, c| s.follow(fragment, w, c));
            c.notify();
        }
    }
}
