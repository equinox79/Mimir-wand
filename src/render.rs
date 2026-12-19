//! `rich` で整えた中身を、白い紙の上に描く

use std::ops::Range;

use gpui::{AnyElement, Div, FontStyle, FontWeight, HighlightStyle, SharedString, StrikethroughStyle, StyledText, UnderlineStyle, div, prelude::*, px, rgb};

use crate::mark::Keys;
use crate::theme::{KEY_COLORS, KEY_INK};
use crate::rich::{Block, Line, Style, Token};

const INK_SUB: u32 = 0x6a737d;
const RULE: u32 = 0xdfe2e8;
const CODE_BG: u32 = 0xeef0f4;

/// 文字の飾りの上に、抽出した言葉の下地を重ねる
fn styled(text: SharedString, base: Vec<(Range<usize>, HighlightStyle)>, keys: &Keys) -> StyledText {
    let found = keys.find(&text).into_iter().map(|(r, n)| {
        let n = n.min(3);
        (r, HighlightStyle { color: Some(rgb(KEY_INK[n]).into()), background_color: Some(rgb(KEY_COLORS[n]).into()), ..Default::default() })
    });
    let all: Vec<_> = gpui::combine_highlights(base, found).collect();
    StyledText::new(text).with_highlights(all)
}

pub fn plain(text: SharedString, keys: &Keys) -> StyledText {
    styled(text, Vec::new(), keys)
}

pub fn code(text: SharedString, marks: &[(Range<usize>, Token)], keys: &Keys) -> StyledText {
    let highlights: Vec<_> = marks
        .iter()
        .filter(|(r, _)| text.get(r.clone()).is_some())
        .map(|(r, token)| {
            let color = match token {
                Token::Comment => 0x6e7781,
                Token::Text => 0x0a6b3d,
                Token::Number => 0x0550ae,
                Token::Keyword => 0xb3246b,
                Token::Name => 0x6f42c1,
                Token::Key => 0x8a5200,
            };
            (r.clone(), HighlightStyle { color: Some(rgb(color).into()), ..Default::default() })
        })
        .collect();
    styled(text, highlights, keys)
}

fn highlight(style: Style) -> HighlightStyle {
    HighlightStyle {
        color: if style.link { Some(rgb(0x1f5fd1).into()) } else { None },
        font_weight: style.bold.then_some(FontWeight::BOLD),
        font_style: style.italic.then_some(FontStyle::Italic),
        background_color: style.code.then(|| rgb(CODE_BG).into()),
        underline: style.link.then(|| UnderlineStyle { thickness: px(1.), ..Default::default() }),
        strikethrough: style.strike.then(|| StrikethroughStyle { thickness: px(1.), ..Default::default() }),
        ..Default::default()
    }
}

fn line(line: &Line, keys: &Keys) -> StyledText {
    styled(line.text.clone().into(), line.spans.iter().map(|(r, s)| (r.clone(), highlight(*s))).collect(), keys)
}

fn block(b: &Block, keys: &Keys) -> AnyElement {
    match b {
        Block::Heading(level, text) => {
            let size = [20., 17., 15., 14., 13., 13.][(*level as usize).clamp(1, 6) - 1];
            div()
                .mt(px(8.))
                .text_size(px(size))
                .font_weight(FontWeight::BOLD)
                .when(*level <= 2, |d| d.pb_1().border_b_1().border_color(rgb(RULE)))
                .child(line(text, keys))
                .into_any_element()
        }
        Block::Paragraph(text) => div().child(line(text, keys)).into_any_element(),
        Block::Item { depth, marker, line: text } => div()
            .flex()
            .gap_2()
            .pl(px(8. + *depth as f32 * 18.))
            .child(div().flex_none().text_color(rgb(INK_SUB)).child(marker.clone()))
            .child(div().flex_1().min_w_0().child(line(text, keys)))
            .into_any_element(),
        Block::Quote(text) => div().pl_3().border_l_4().border_color(rgb(RULE)).text_color(rgb(INK_SUB)).child(line(text, keys)).into_any_element(),
        Block::Code { lang, text } => {
            let marks = crate::rich::highlight(lang, text);
            div()
                .p_3()
                .rounded_md()
                .bg(rgb(CODE_BG))
                .font_family("Consolas")
                .text_size(px(12.))
                .child(code(text.clone().into(), &marks, keys))
                .into_any_element()
        }
        Block::Table(rows) => {
            let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
            let row = |(n, cells): (usize, &Vec<Line>)| -> Div {
                div()
                    .flex()
                    .border_b_1()
                    .border_color(rgb(RULE))
                    .when(n == 0, |d| d.bg(rgb(CODE_BG)).font_weight(FontWeight::BOLD))
                    .children((0..columns).map(|i| div().flex_1().min_w_0().px_2().py_1().border_r_1().border_color(rgb(RULE)).when_some(cells.get(i), |d, cell| d.child(line(cell, keys)))))
            };
            div().flex_none().border_t_1().border_l_1().border_color(rgb(RULE)).text_size(px(12.)).children(rows.iter().enumerate().map(row)).into_any_element()
        }
        Block::Rule => div().h(px(1.)).flex_none().bg(rgb(RULE)).into_any_element(),
    }
}

pub fn document(blocks: &[Block], keys: &Keys) -> Div {
    div().flex().flex_col().gap_2().children(blocks.iter().map(|b| block(b, keys)))
}
