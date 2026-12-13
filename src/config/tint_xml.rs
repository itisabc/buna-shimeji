use std::path::Path;

use roxmltree::Node;

use crate::tint::{Palette, PaletteColor, StartPhase, TintMode, TintStyle};

use super::xml::{element_children, parse_document, read_file, Cx};
use super::{ConfigError, TintConfig, LOG_TARGET};

/// 旧形式の色宣言は無視するので、黙って色が消えないように警告する。
pub(super) fn warn_legacy_tint(cx: &Cx, root: Node) {
    let has_tint_attribute = root.attribute("Tint").is_some();
    let has_palette = element_children(root, "TintPalette").next().is_some();
    if has_tint_attribute || has_palette {
        log::warn!(
            target: LOG_TARGET,
            "{}:{}: the colour declaration moved to conf/<set>/tint.xml: ignoring `Tint` / <TintPalette> here",
            cx.file,
            cx.line_of(root)
        );
    }
}

/// `tint.xml`（set の色の宣言）を読む。
///
/// ルート `<TintPalette>` の属性がモードと既定値、子 `<Color>` が色（と出現の許可）。
/// 読み込み・パースに失敗した場合は警告して無色にし、起動は止めない。
/// ファイルがない場合は警告なしで無色にする。
pub fn parse_tint(path: &Path) -> TintConfig {
    if !path.is_file() {
        return TintConfig::default();
    }
    match read_tint(path) {
        Ok(config) => config,
        Err(err) => {
            log::warn!(target: LOG_TARGET, "{err}: treating as no colouring");
            TintConfig::default()
        }
    }
}

fn read_tint(path: &Path) -> Result<TintConfig, ConfigError> {
    let text = read_file(path)?;
    let doc = parse_document(&text, path)?;
    let cx = Cx::new(&doc, path);
    let root = doc.root_element();
    if root.tag_name().name() != "TintPalette" {
        return cx.error(
            root,
            format!("unknown root tag `{}`", root.tag_name().name()),
        );
    }

    let style = parse_tint_style(&cx, root);
    // `<Color>` の省略値は宣言値に依存するため、宣言 → 色の順に読む
    let palette = parse_tint_colours(&cx, root, &style);
    Ok(TintConfig { style, palette })
}

/// ルート `<TintPalette>` の宣言（モードと既定値）を読む。
///
/// `Mode` の値は `random`（出現のたびに許可色から抽選）/ `cycle`（全色相を回す。別名 `rainbow`）。
/// **省略・`off`・`none` = 色づけなし**で、それ以外の値（`within` / `steps` / `#RRGGBB` など）は
/// **警告 + 無色**（起動は止めない）。
fn parse_tint_style(cx: &Cx, root: Node) -> TintStyle {
    let mut style = TintStyle::default();
    let Some(text) = root.attribute("Mode") else {
        return style;
    };
    style.mode = match text {
        "off" | "none" => TintMode::Off,
        "rainbow" | "cycle" => TintMode::Cycle,
        "random" => TintMode::Random,
        other => {
            log::warn!(
                target: LOG_TARGET,
                "{}:{}: unknown Mode value `{other}`: treating as no tinting",
                cx.file,
                cx.line_of(root)
            );
            TintMode::Off
        }
    };
    // 回転速度の既定は「回す宣言のときだけ 150」。抽選（random）では 0（出現時に固定される）
    let default_rotate = if style.mode == TintMode::Cycle {
        crate::tint::DEFAULT_ROTATE
    } else {
        0.0
    };
    style.rotate = tint_num_attr(cx, root, "Speed", default_rotate);
    style.sat = tint_num_attr(cx, root, "Sat", crate::tint::DEFAULT_SAT);
    style.lum = tint_num_attr(cx, root, "Lum", crate::tint::DEFAULT_LUM);
    style.glow = tint_num_attr(cx, root, "Glow", crate::tint::DEFAULT_GLOW);
    style.start = tint_start_attr(cx, root, "Start");
    style
}

/// ルート属性の初期位相（`Start`）。**未指定 = 抽選**（出現のたびに位相を決める）。
///
/// 値は 0 以上 360 未満へ wrap する（負値と 360 以上を許す）。不正値は警告して
/// **未指定と同じ扱い（抽選）**にする。
fn tint_start_attr(cx: &Cx, node: Node, name: &str) -> StartPhase {
    let Some(text) = node.attribute(name) else {
        return StartPhase::Random;
    };
    match finite_number(text) {
        Some(value) => StartPhase::Fixed(value.rem_euclid(360.0)),
        None => {
            log::warn!(
                target: LOG_TARGET,
                "{}:{}: invalid {name} `{text}`: drawing the phase at spawn",
                cx.file,
                cx.line_of(node)
            );
            StartPhase::Random
        }
    }
}

/// ルート属性の数値。未指定は `default`、パース失敗・非有限は警告 + `default`。
fn tint_num_attr(cx: &Cx, node: Node, name: &str, default: f32) -> f32 {
    let Some(text) = node.attribute(name) else {
        return default;
    };
    match finite_number(text) {
        Some(value) => value,
        None => {
            log::warn!(
                target: LOG_TARGET,
                "{}:{}: invalid {name} `{text}`: using {default}",
                cx.file,
                cx.line_of(node)
            );
            default
        }
    }
}

/// ルート `<TintPalette>` の `<Color>` を読む。無ければ空（= 色なし）。
///
/// `<Color>` は `Id` が必須。`Id` 欠落・不正な文字・重複は**その色だけ**捨てて警告する
/// （重複は先勝ち = 最初に書いた色が残る）。数値の不正も同じ扱い（起動は止めない）。
fn parse_tint_colours(cx: &Cx, root: Node, decl: &TintStyle) -> Palette {
    let mut colors: Vec<PaletteColor> = Vec::new();
    for color in element_children(root, "Color") {
        let Some(parsed) = parse_palette_color(cx, color, decl) else {
            continue;
        };
        if colors.iter().any(|kept| kept.id == parsed.id) {
            log::warn!(
                target: LOG_TARGET,
                "{}:{}: duplicate colour Id `{}`: keeping the first",
                cx.file,
                cx.line_of(color),
                parsed.id
            );
            continue;
        }
        colors.push(parsed);
    }
    Palette::from_colors(colors)
}

/// `<Color>` 1 色。`Id` 欠落・不正な `Id` と不正な数値は警告 + `None`（その色を捨てる）。
fn parse_palette_color(cx: &Cx, node: Node, decl: &TintStyle) -> Option<PaletteColor> {
    let line = cx.line_of(node);
    let Some(id) = trimmed_attr(node, "Id") else {
        log::warn!(target: LOG_TARGET, "{}:{line}: <Color> without Id: skipped", cx.file);
        return None;
    };
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        log::warn!(target: LOG_TARGET, "{}:{line}: invalid colour Id `{id}`: skipped", cx.file);
        return None;
    }
    Some(PaletteColor {
        id: id.to_string(),
        // `Name` 省略時は `Id` を表示名にする（辞書は通さない = 作者データ）
        name: trimmed_attr(node, "Name").unwrap_or(id).to_string(),
        hue: palette_num_attr(cx, node, "Hue", 0.0)?.rem_euclid(360.0),
        sat: palette_num_attr(cx, node, "Sat", decl.sat)?,
        lum: palette_num_attr(cx, node, "Lum", decl.lum)?,
        glow: palette_num_attr(cx, node, "Glow", decl.glow)?,
        allowed: palette_bool_attr(cx, node, "Allowed", true),
    })
}

/// `<Color>` の真偽属性（`Allowed`）。未指定は `default`、`true` / `false` 以外は警告 + `default`。
///
/// 出現を許可するかの判定は `false` だけが「出さない」（省略 = 許可）なので、
/// タイポを黙って「出さない」に倒さないよう既定へ戻して知らせる。
fn palette_bool_attr(cx: &Cx, node: Node, name: &str, default: bool) -> bool {
    let Some(text) = node.attribute(name) else {
        return default;
    };
    match text.trim().to_ascii_lowercase().as_str() {
        "true" => true,
        "false" => false,
        _ => {
            log::warn!(
                target: LOG_TARGET,
                "{}:{}: invalid {name} `{text}`: using {}",
                cx.file,
                cx.line_of(node),
                if default { "true" } else { "false" }
            );
            default
        }
    }
}

/// `<Color>` の数値属性。未指定は `default`、パース失敗・非有限は警告 + `None`（その色を捨てる）。
fn palette_num_attr(cx: &Cx, node: Node, name: &str, default: f32) -> Option<f32> {
    let Some(text) = node.attribute(name) else {
        return Some(default);
    };
    match finite_number(text) {
        Some(value) => Some(value),
        None => {
            log::warn!(
                target: LOG_TARGET,
                "{}:{}: invalid {name} `{text}`: dropping this colour",
                cx.file,
                cx.line_of(node)
            );
            None
        }
    }
}

fn finite_number(text: &str) -> Option<f32> {
    text.trim().parse::<f32>().ok().filter(|v| v.is_finite())
}

fn trimmed_attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attribute(name)
        .map(str::trim)
        .filter(|v| !v.is_empty())
}
