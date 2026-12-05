use super::xml::{Node, visit};
use crate::office::{Package, invalid};
use std::{
    collections::{HashMap, HashSet},
    io,
};
fn related(package: &Package, part: &str) -> io::Result<Option<String>> {
    package.related_xml(
        &format!("http://schemas.openxmlformats.org/officeDocument/2006/relationships/{part}"),
        &format!("http://purl.oclc.org/ooxml/officeDocument/relationships/{part}"),
    )
}
#[derive(Default, Clone, Copy)]
pub struct ParaStyle {
    pub heading: Option<usize>,
    pub code: bool,
    pub quote: bool,
    pub num: Option<u32>,
    pub level: Option<usize>,
}
#[derive(Default)]
pub struct Styles {
    paragraphs: HashMap<String, (ParaStyle, String)>,
    characters: HashMap<String, (RunStyle, String)>,
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct RunStyle {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub double_strike: bool,
    pub code: bool,
    pub hidden: bool,
}
impl RunStyle {
    fn from_definition(id: &str, props: Option<&Node>) -> Self {
        let enabled = |name| props.is_some_and(|r| r.enabled(name));
        Self {
            bold: enabled("b"),
            italic: enabled("i"),
            strike: enabled("strike"),
            double_strike: enabled("dstrike"),
            hidden: enabled("vanish"),
            code: matches!(id, "VerbatimChar" | "CodeChar"),
        }
    }
}
fn integer<T: std::str::FromStr>(text: Option<&str>) -> Option<T> {
    text?.parse().ok()
}
impl ParaStyle {
    fn update(&mut self, props: &Node) {
        if let Some(level) = integer::<usize>(props.val("outlineLvl")) {
            self.heading = level.checked_add(1).filter(|l| *l <= 6);
        }
        if let Some(num) = props.child("numPr") {
            self.num = integer(num.val("numId")).or(self.num);
            self.level = integer(num.val("ilvl")).or(self.level);
        }
    }
}
impl Styles {
    pub fn load(p: &Package) -> io::Result<Self> {
        let mut styles = Self::default();
        if let Some(xml) = related(p, "styles")? {
            visit(&xml, "styles", |n| {
                if n.name == "style"
                    && n.attr("type") == Some("character")
                    && let Some(id) = n.attr("styleId")
                {
                    styles.characters.insert(
                        id.into(),
                        (
                            RunStyle::from_definition(id, n.child("rPr")),
                            n.val("basedOn").unwrap_or("").into(),
                        ),
                    );
                }
                if n.name == "style"
                    && n.attr("type") == Some("paragraph")
                    && let Some(id) = n.attr("styleId")
                {
                    let name = n
                        .val("name")
                        .unwrap_or(id)
                        .to_ascii_lowercase()
                        .replace(' ', "");
                    let mut style = ParaStyle {
                        heading: name
                            .strip_prefix("heading")
                            .and_then(|n| n.parse().ok())
                            .filter(|n| (1..=6).contains(n)),
                        code: name == "sourcecode" || id == "SourceCode",
                        quote: matches!(
                            name.as_str(),
                            "blockquote" | "blocktext" | "quote" | "intensequote"
                        ),
                        ..Default::default()
                    };
                    if let Some(props) = n.child("pPr") {
                        style.update(props);
                    }
                    styles
                        .paragraphs
                        .insert(id.into(), (style, n.val("basedOn").unwrap_or("").into()));
                }
                Ok(())
            })?;
        }
        Ok(styles)
    }
    pub(super) fn run(&self, r: &Node) -> io::Result<RunStyle> {
        let mut id = r.val("rStyle").unwrap_or("");
        let mut style = RunStyle {
            code: matches!(id, "VerbatimChar" | "CodeChar"),
            ..Default::default()
        };
        let mut seen = HashSet::new();
        while let Some((s, parent)) = self.characters.get(id) {
            if !seen.insert(id) {
                return Err(invalid(crate::i18n::tr("Word 字符样式继承成环")));
            }
            // These Word properties toggle inherited values in a style definition.
            style.bold ^= s.bold;
            style.italic ^= s.italic;
            style.strike ^= s.strike;
            style.double_strike |= s.double_strike;
            style.hidden ^= s.hidden;
            style.code |= s.code;
            id = parent;
        }
        for (name, flag) in [
            ("b", &mut style.bold),
            ("i", &mut style.italic),
            ("strike", &mut style.strike),
            ("dstrike", &mut style.double_strike),
            ("vanish", &mut style.hidden),
        ] {
            if r.child(name).is_some() {
                *flag = r.enabled(name);
            }
        }
        Ok(style)
    }
    pub(super) fn paragraph(&self, p: &Node) -> io::Result<ParaStyle> {
        let Some(props) = p.child("pPr") else {
            return Ok(ParaStyle::default());
        };
        let mut out = self.inherited(props.val("pStyle").unwrap_or(""))?;
        out.update(props);
        Ok(out)
    }
    pub(crate) fn inherited<'a>(&'a self, mut id: &'a str) -> io::Result<ParaStyle> {
        let mut seen = HashSet::new();
        let mut out = ParaStyle::default();
        while let Some((s, parent)) = self.paragraphs.get(id) {
            if !seen.insert(id) {
                return Err(invalid(crate::i18n::tr("Word 段落样式继承成环")));
            }
            out.heading = out.heading.or(s.heading);
            out.code |= s.code;
            out.quote |= s.quote;
            out.num = out.num.or(s.num);
            out.level = out.level.or(s.level);
            id = parent;
        }
        Ok(out)
    }
}
#[derive(Clone, Default)]
struct Level {
    format: String,
    start: u32,
    pattern: String,
    restart: Option<usize>,
}
impl Level {
    fn read(n: &Node) -> Self {
        Self {
            format: n.val("numFmt").unwrap_or("decimal").into(),
            start: integer(n.val("start")).unwrap_or(1),
            pattern: n.val("lvlText").unwrap_or("").into(),
            restart: integer(n.val("lvlRestart")),
        }
    }
}
#[derive(Default)]
struct Instance {
    base: u32,
    overrides: HashMap<usize, Level>,
    starts: HashMap<usize, u32>,
}
#[derive(Default)]
pub struct Lists {
    abstracts: HashMap<(u32, usize), Level>,
    instances: HashMap<u32, Instance>,
    counts: HashMap<(u32, usize), u32>,
}
impl Lists {
    pub fn load(p: &Package) -> io::Result<Self> {
        let mut out = Self::default();
        if let Some(xml) = related(p, "numbering")? {
            visit(&xml, "numbering", |n| {
                if n.name == "abstractNum"
                    && let Some(id) = integer(n.attr("abstractNumId"))
                {
                    for lvl in n.children.iter().filter(|n| n.name == "lvl") {
                        if let Some(index) = integer(lvl.attr("ilvl")) {
                            out.abstracts.insert((id, index), Level::read(lvl));
                        }
                    }
                }
                if n.name == "num"
                    && let Some(id) = integer(n.attr("numId"))
                    && let Some(base) = integer(n.val("abstractNumId"))
                {
                    let mut inst = Instance {
                        base,
                        ..Default::default()
                    };
                    for lvl in n.children.iter().filter(|n| n.name == "lvlOverride") {
                        if let Some(index) = integer(lvl.attr("ilvl")) {
                            if let Some(start) = integer(lvl.val("startOverride")) {
                                inst.starts.insert(index, start);
                            }
                            if let Some(spec) = lvl.child("lvl") {
                                inst.overrides.insert(index, Level::read(spec));
                            }
                        }
                    }
                    out.instances.insert(id, inst);
                }
                Ok(())
            })?;
        }
        Ok(out)
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }
    pub(crate) fn reset(&mut self) {
        self.counts.clear();
    }
    pub fn marker(&mut self, num: u32, level: usize) -> io::Result<(String, bool)> {
        self.next_marker(num, level)
            .map(|(simple, custom, _)| (simple, custom))
    }
    pub(crate) fn next_marker(
        &mut self,
        num: u32,
        level: usize,
    ) -> io::Result<(String, bool, Option<String>)> {
        let inst = self
            .instances
            .get(&num)
            .ok_or_else(|| invalid(crate::i18n::tr("文档缺少列表编号定义")))?;
        let spec = |index: usize| {
            inst.overrides
                .get(&index)
                .or_else(|| self.abstracts.get(&(inst.base, index)))
        };
        let lvl = spec(level).ok_or_else(|| invalid(crate::i18n::tr("文档缺少列表层级定义")))?;
        self.counts.retain(|&(id, at), _| {
            id != num
                || at <= level
                || spec(at).is_none_or(|s| s.restart.unwrap_or(at) != level + 1)
        });
        let count = self
            .counts
            .entry((num, level))
            .or_insert_with(|| inst.starts.get(&level).copied().unwrap_or(lvl.start));
        let value = *count;
        *count = count.saturating_add(1);
        if lvl.format == "bullet" || lvl.format == "none" {
            let label = (lvl.format == "bullet"
                && !lvl.pattern.is_empty()
                && !lvl
                    .pattern
                    .chars()
                    .any(|ch| ('\u{e000}'..='\u{f8ff}').contains(&ch)))
            .then(|| lvl.pattern.clone());
            return Ok(("-".into(), false, label));
        }
        let display = || -> Option<String> {
            let mut text = String::new();
            let mut chars = lvl.pattern.chars().peekable();
            while let Some(ch) = chars.next() {
                if ch == '%' && chars.peek().is_some_and(|c| ('1'..='9').contains(c)) {
                    let part = chars.next()?.to_digit(10)? as usize - 1;
                    let def = spec(part)?;
                    if part > level || def.format != "decimal" {
                        return None;
                    }
                    let number = self
                        .counts
                        .get(&(num, part))
                        .map(|n| n.saturating_sub(1))
                        .unwrap_or_else(|| inst.starts.get(&part).copied().unwrap_or(def.start));
                    text.push_str(&number.to_string());
                } else {
                    text.push(ch);
                }
            }
            (!text.is_empty()).then_some(text)
        };
        Ok((
            format!("{value}."),
            lvl.format != "decimal" || lvl.pattern != format!("%{}.", level + 1),
            display(),
        ))
    }
}
