use std::fmt::Display;
use std::fs;
use std::path::Path;

use roxmltree::{Document, Node};

use super::script::Variable;
use super::{ConfigError, VarMap};

/// XML 要素のネスト深さの上限。再帰パース時のスタックオーバーフローを防ぐ。
const MAX_XML_NESTING: usize = 128;

pub(super) fn read_file(path: &Path) -> Result<String, ConfigError> {
    fs::read_to_string(path).map_err(|e| ConfigError {
        file: path.display().to_string(),
        line: 0,
        reason: format!("failed to read conf file: {e}"),
    })
}

/// XML テキストを roxmltree ドキュメントへ。BOM（UTF-8）は roxmltree が自動処理する。
/// 先に要素ネスト深さを事前スキャンして過深入力を弾く。
pub(super) fn parse_document<'a>(text: &'a str, path: &Path) -> Result<Document<'a>, ConfigError> {
    check_xml_nesting(text, path)?;
    Document::parse(text).map_err(|e| ConfigError {
        file: path.display().to_string(),
        line: e.pos().row,
        reason: format!("failed to parse XML: {e}"),
    })
}

/// 生 XML テキストの要素ネスト深さを事前スキャンし、上限超過なら ConfigError を返す。
/// roxmltree 自身の `parse_element` / `parse_content` が要素ネストで再帰するため、
/// `Document::parse` に渡す前に生テキスト段階で拒否しないとスタックオーバーフローする。
/// コメント / CDATA / PI / DOCTYPE と引用符内は読み飛ばし、開始/終了タグで深さを数える。
fn check_xml_nesting(text: &str, path: &Path) -> Result<(), ConfigError> {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut depth = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"<!--") {
            i += 4;
            while i < bytes.len() && !bytes[i..].starts_with(b"-->") {
                i += 1;
            }
            i = (i + 3).min(bytes.len());
            continue;
        }
        if bytes[i..].starts_with(b"<![CDATA[") {
            i += 9;
            while i < bytes.len() && !bytes[i..].starts_with(b"]]>") {
                i += 1;
            }
            i = (i + 3).min(bytes.len());
            continue;
        }
        if bytes[i..].starts_with(b"</") {
            depth = depth.saturating_sub(1);
            i = skip_tag(bytes, i + 2);
            continue;
        }
        if bytes[i..].starts_with(b"<?") || bytes[i..].starts_with(b"<!") {
            // 宣言 / PI / DOCTYPE は深さに数えない
            i = skip_tag(bytes, i + 2);
            continue;
        }
        // 開始タグ。`>` 直前の非空白が `/` なら自己閉じで深さは増えない。
        let after = skip_tag(bytes, i + 1);
        let mut k = after;
        let mut self_closing = false;
        while k > i + 1 {
            k -= 1;
            let b = bytes[k];
            if b == b'>' || b.is_ascii_whitespace() {
                continue;
            }
            self_closing = b == b'/';
            break;
        }
        if !self_closing {
            depth += 1;
            if depth > MAX_XML_NESTING {
                let line = bytes[..i].iter().filter(|b| **b == b'\n').count() as u32 + 1;
                return Err(ConfigError {
                    file: path.display().to_string(),
                    line,
                    reason: format!("XML element nesting too deep (limit {MAX_XML_NESTING})"),
                });
            }
        }
        i = after;
    }
    Ok(())
}

/// 引用符内を飛ばしつつ `>` まで読み飛ばし、`>` の次を返す。
fn skip_tag(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                i += 1;
            }
            b'>' => return i + 1,
            _ => i += 1,
        }
    }
    i
}

pub(super) fn elements<'a, 'input>(
    node: Node<'a, 'input>,
) -> impl Iterator<Item = Node<'a, 'input>> + 'a {
    node.children().filter(Node::is_element)
}

/// 直接の子要素のうちローカル名が一致するものを順に返す（名前空間はローカル名比較）。
pub(super) fn element_children<'a, 'input>(
    node: Node<'a, 'input>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'input>> + 'a {
    elements(node).filter(move |n| n.tag_name().name() == name)
}

pub(super) fn parse_bool(value: &str) -> bool {
    value.eq_ignore_ascii_case("true")
}

pub(super) fn bool_attr(node: Node, name: &str) -> bool {
    node.attribute(name).is_some_and(parse_bool)
}

pub(super) fn variable_attrs(node: Node, excluded: impl Fn(&str) -> bool) -> VarMap {
    let mut attrs = VarMap::new();
    for attr in node.attributes().filter(|attr| !excluded(attr.name())) {
        attrs.insert(attr.name().to_string(), Variable::parse(attr.value()));
    }
    attrs
}

/// パース進行の共有状態（ドキュメント参照 + ファイル名）。エラーに行番号を付ける。
pub(super) struct Cx<'doc, 'input> {
    doc: &'doc Document<'input>,
    pub(super) file: String,
}

impl<'doc, 'input> Cx<'doc, 'input> {
    pub(super) fn new(doc: &'doc Document<'input>, path: &Path) -> Self {
        Cx {
            doc,
            file: path.display().to_string(),
        }
    }

    pub(super) fn mascot_root(&self) -> Result<Node<'doc, 'input>, ConfigError> {
        let root = self.doc.root_element();
        if root.tag_name().name() != "Mascot" {
            return self.error(
                root,
                format!("unknown root tag: {}", root.tag_name().name()),
            );
        }
        Ok(root)
    }

    pub(super) fn required_attr(
        &self,
        node: Node<'doc, 'input>,
        name: &str,
        owner: impl Display,
    ) -> Result<&'doc str, ConfigError> {
        node.attribute(name).ok_or_else(|| {
            self.error_value(node, format!("{owner} is missing the {name} attribute"))
        })
    }

    pub(super) fn integer(
        &self,
        node: Node<'doc, 'input>,
        text: &str,
        label: impl Display,
    ) -> Result<i32, ConfigError> {
        text.parse()
            .map_err(|_| self.error_value(node, format!("{label} is not a valid integer: {text}")))
    }

    /// 要素ノードの行番号。range 先端 = 開始タグ（`<`）の位置。
    pub(super) fn line_of(&self, node: Node<'doc, 'input>) -> u32 {
        self.doc.text_pos_at(node.range().start).row
    }

    pub(super) fn error_value(
        &self,
        node: Node<'doc, 'input>,
        reason: impl Into<String>,
    ) -> ConfigError {
        ConfigError {
            file: self.file.clone(),
            line: self.line_of(node),
            reason: reason.into(),
        }
    }

    pub(super) fn error<T>(
        &self,
        node: Node<'doc, 'input>,
        reason: impl Into<String>,
    ) -> Result<T, ConfigError> {
        Err(self.error_value(node, reason))
    }

    pub(super) fn check_nesting(
        &self,
        node: Node<'doc, 'input>,
        depth: usize,
    ) -> Result<(), ConfigError> {
        if depth > MAX_XML_NESTING {
            Err(self.error_value(
                node,
                format!("XML element nesting too deep (limit {MAX_XML_NESTING})"),
            ))
        } else {
            Ok(())
        }
    }
}
