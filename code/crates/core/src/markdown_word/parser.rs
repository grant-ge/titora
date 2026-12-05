//! Borrowed GFM syntax tree. Each parser owns a private document.
use std::{
    ffi::{CStr, c_char, c_int, c_void},
    io,
    marker::PhantomData,
    ptr::NonNull,
    sync::Once,
};
type Ptr = *mut c_void;
unsafe extern "C" {
    fn cmark_gfm_core_extensions_ensure_registered();
    fn cmark_find_syntax_extension(name: *const c_char) -> Ptr;
    fn cmark_parser_attach_syntax_extension(parser: Ptr, ext: Ptr) -> c_int;
    fn cmark_parser_new(options: c_int) -> Ptr;
    fn cmark_parser_feed(parser: Ptr, text: *const c_char, len: usize);
    fn cmark_parser_finish(parser: Ptr) -> Ptr;
    fn cmark_parser_free(parser: Ptr);
    fn cmark_node_free(node: Ptr);
    fn cmark_node_first_child(node: Ptr) -> Ptr;
    fn cmark_node_next(node: Ptr) -> Ptr;
    fn cmark_node_get_type_string(node: Ptr) -> *const c_char;
    fn cmark_node_get_literal(node: Ptr) -> *const c_char;
    fn cmark_node_get_url(node: Ptr) -> *const c_char;
    fn cmark_node_get_heading_level(node: Ptr) -> c_int;
    fn cmark_node_get_list_type(node: Ptr) -> c_int;
    fn cmark_node_get_list_start(node: Ptr) -> c_int;
    fn cmark_node_get_string_content(node: Ptr) -> *const c_char;
    fn cmark_node_get_start_column(node: Ptr) -> c_int;
    fn cmark_node_get_end_line(node: Ptr) -> c_int;
    fn cmark_node_get_end_column(node: Ptr) -> c_int;
    fn cmark_render_commonmark(node: Ptr, options: c_int, width: c_int) -> *mut c_char;
    fn cmark_get_default_mem_allocator() -> *const CmarkMem;
    fn cmark_node_get_start_line(node: Ptr) -> c_int;
    fn cmark_gfm_extensions_get_tasklist_item_checked(node: Ptr) -> bool;
    fn cmark_gfm_extensions_get_table_columns(node: Ptr) -> u16;
    fn cmark_gfm_extensions_get_table_alignments(node: Ptr) -> *const u8;
}
// cmark_mem is part of the cmark-gfm public C ABI.
#[repr(C)]
struct CmarkMem {
    calloc: unsafe extern "C" fn(usize, usize) -> Ptr,
    realloc: unsafe extern "C" fn(Ptr, usize) -> Ptr,
    free: unsafe extern "C" fn(Ptr),
}

pub struct Tree(NonNull<c_void>);
impl Drop for Tree {
    fn drop(&mut self) {
        unsafe { cmark_node_free(self.0.as_ptr()) };
    }
}
impl Tree {
    pub fn parse(text: &str) -> io::Result<Self> {
        static REGISTER: Once = Once::new();
        REGISTER.call_once(|| unsafe { cmark_gfm_core_extensions_ensure_registered() });
        let p = NonNull::new(unsafe { cmark_parser_new(0) })
            .ok_or_else(|| io::Error::other(crate::i18n::tr("Markdown 解析器初始化失败")))?
            .as_ptr();
        for name in [c"table", c"tasklist", c"strikethrough", c"autolink"] {
            let ext = unsafe { cmark_find_syntax_extension(name.as_ptr()) };
            if ext.is_null() || unsafe { cmark_parser_attach_syntax_extension(p, ext) } == 0 {
                unsafe { cmark_parser_free(p) };
                return Err(io::Error::other(crate::i18n::tr("缺少 Markdown 扩展")));
            }
        }
        let root = unsafe {
            cmark_parser_feed(p, text.as_ptr().cast(), text.len());
            let root = cmark_parser_finish(p);
            cmark_parser_free(p);
            root
        };
        NonNull::new(root)
            .map(Self)
            .ok_or_else(|| io::Error::other(crate::i18n::tr("无法解析 Markdown")))
    }
    pub fn root(&self) -> Node<'_> {
        Node(self.0, PhantomData)
    }
}
#[derive(Clone, Copy)]
pub struct Node<'a>(NonNull<c_void>, PhantomData<&'a Tree>);
impl<'a> Node<'a> {
    pub fn children(self) -> impl Iterator<Item = Self> {
        let first = NonNull::new(unsafe { cmark_node_first_child(self.0.as_ptr()) });
        std::iter::successors(first, |node| {
            NonNull::new(unsafe { cmark_node_next(node.as_ptr()) })
        })
        .map(|p| Node(p, PhantomData))
    }
    fn string(self, f: unsafe extern "C" fn(Ptr) -> *const c_char) -> &'a str {
        let p = unsafe { f(self.0.as_ptr()) };
        if p.is_null() {
            ""
        } else {
            unsafe { CStr::from_ptr(p) }
                .to_str()
                .expect("UTF-8 parser input")
        }
    }
    pub fn kind(self) -> &'a str {
        self.string(cmark_node_get_type_string)
    }
    pub fn text(self) -> &'a str {
        self.string(cmark_node_get_literal)
    }
    pub fn url(self) -> &'a str {
        self.string(cmark_node_get_url)
    }
    pub fn heading(self) -> i32 {
        unsafe { cmark_node_get_heading_level(self.0.as_ptr()) }
    }
    pub fn ordered(self) -> bool {
        unsafe { cmark_node_get_list_type(self.0.as_ptr()) == 2 }
    }
    pub fn start(self) -> i32 {
        unsafe { cmark_node_get_list_start(self.0.as_ptr()) }
    }
    pub fn line(self) -> i32 {
        unsafe { cmark_node_get_start_line(self.0.as_ptr()) }
    }
    pub(crate) fn block_content(self) -> &'a str {
        self.string(cmark_node_get_string_content)
    }
    pub(crate) fn end_line(self) -> i32 {
        unsafe { cmark_node_get_end_line(self.0.as_ptr()) }
    }
    pub(crate) fn byte_span(self, line_starts: &[usize]) -> Option<std::ops::Range<usize>> {
        let line = |n: i32| {
            line_starts
                .get(usize::try_from(n).ok()?.checked_sub(1)?)
                .copied()
        };
        unsafe {
            let ptr = self.0.as_ptr();
            let start = line(self.line())?.checked_add(
                usize::try_from(cmark_node_get_start_column(ptr))
                    .ok()?
                    .checked_sub(1)?,
            )?;
            let end = line(cmark_node_get_end_line(ptr))?
                .checked_add(usize::try_from(cmark_node_get_end_column(ptr)).ok()?)?;
            Some(start..end)
        }
    }

    pub(crate) fn commonmark(self) -> io::Result<String> {
        unsafe {
            let rendered = NonNull::new(cmark_render_commonmark(self.0.as_ptr(), 0, 0))
                .ok_or_else(|| io::Error::other(crate::i18n::tr("Markdown 预览排版失败")))?;
            let result = CStr::from_ptr(rendered.as_ptr())
                .to_str()
                .map(str::to_owned)
                .map_err(io::Error::other);
            ((*cmark_get_default_mem_allocator()).free)(rendered.as_ptr().cast());
            result
        }
    }

    pub fn checked(self) -> bool {
        unsafe { cmark_gfm_extensions_get_tasklist_item_checked(self.0.as_ptr()) }
    }
    pub fn alignments(self) -> Vec<u8> {
        let n = unsafe { cmark_gfm_extensions_get_table_columns(self.0.as_ptr()) };
        let p = unsafe { cmark_gfm_extensions_get_table_alignments(self.0.as_ptr()) };
        if p.is_null() {
            vec![0; n.into()]
        } else {
            unsafe { std::slice::from_raw_parts(p, n.into()) }.to_vec()
        }
    }
    pub fn column_weights(self) -> Vec<u32> {
        let mut weights = vec![4; self.alignments().len()];
        for row in self.children() {
            for (weight, cell) in weights.iter_mut().zip(row.children()) {
                let width: usize = cell
                    .plain()
                    .chars()
                    .map(|c| if c.is_ascii() { 1 } else { 2 })
                    .sum();
                *weight = (*weight).max(width.clamp(4, 48) as u32);
            }
        }
        weights
    }
    pub fn heading_slug(self) -> String {
        self.plain()
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-'))
            .map(|c| if c == ' ' { '-' } else { c })
            .collect()
    }
    pub fn plain(self) -> String {
        let mut text = String::new();
        let mut pending = vec![self];
        while let Some(n) = pending.pop() {
            text.push_str(n.text());
            let start = pending.len();
            pending.extend(n.children());
            pending[start..].reverse();
        }
        text
    }
}
