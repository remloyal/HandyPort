use cpui::Ui;

use crate::i18n::tr;
use crate::session::{HighlightColor, HighlightRule, Session};
use crate::text_utils::{format_highlight_rules, parse_highlight_rules};

pub(crate) fn highlight_dialog_ui(ui: &mut Ui<'_>, session: &mut Session) {
    if !ui.is_dialog_open("highlight_rules") {
        session.highlight_editor_loaded = false;
        return;
    }
    if !session.highlight_editor_loaded {
        session.highlight_editor = parse_highlight_rules(&session.log_keywords);
        session.highlight_editor_loaded = true;
    }
    let mut apply = false;
    ui.dialog("highlight_rules")
        .title(tr("高亮规则", "Highlight Rules"))
        .children(|ui| {
        ui.text(tr(
            "日志行命中关键字时按规则颜色高亮（不区分大小写，按列表顺序取第一条匹配）。",
            "Log lines are highlighted with the rule color when a keyword matches (case-insensitive, first match in list order).",
        ))
        .text_sm()
        .muted();
        let mut remove: Option<usize> = None;
        for index in 0..session.highlight_editor.len() {
            ui.row()
                .w_fill()
                .gap(6.0)
                .items_center()
                .children(|ui| {
                    ui.text(tr("关键字", "Keyword")).text_sm().muted();
                    if ui
                        .text_input(&mut session.highlight_editor[index].keyword)
                        .mono()
                        .w_fill()
                        .placeholder(tr("要匹配的文字", "Text to match"))
                        .changed()
                    {
                        apply = true;
                    }
                    ui.text(tr("颜色", "Color")).text_sm().muted();
                    let colors: Vec<(HighlightColor, &str)> = HighlightColor::ALL
                        .iter()
                        .map(|color| {
                            let label = match color {
                                HighlightColor::Red => tr("红色", "Red"),
                                HighlightColor::Orange => tr("橙色", "Orange"),
                                HighlightColor::Yellow => tr("黄色", "Yellow"),
                                HighlightColor::Green => tr("绿色", "Green"),
                                HighlightColor::Blue => tr("蓝色", "Blue"),
                                HighlightColor::Purple => tr("紫色", "Purple"),
                                HighlightColor::Cyan => tr("青色", "Cyan"),
                            };
                            (*color, label)
                        })
                        .collect();
                    if ui
                        .select(&mut session.highlight_editor[index].color, &colors)
                        .w(88)
                        .changed()
                    {
                        apply = true;
                    }
                    if ui.button(tr("删除", "Delete")).small().clicked() {
                        remove = Some(index);
                    }
                });
        }
        if let Some(index) = remove {
            session.highlight_editor.remove(index);
            apply = true;
        }
        if session.highlight_editor.is_empty() {
            ui.text(tr(
                "暂无规则，点击下方“添加规则”创建",
                "No rules yet. Click “Add Rule” below to create one",
            ))
            .text_sm()
            .muted();
        }
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            if ui.button(tr("+ 添加规则", "+ Add Rule")).small().clicked() {
                session.highlight_editor.push(HighlightRule {
                    keyword: String::new(),
                    color: HighlightColor::Yellow,
                });
                apply = true;
            }
            ui.spacer();
            if ui.button(tr("应用", "Apply")).small().clicked() {
                apply = true;
            }
            if ui.button(tr("关闭", "Close")).small().clicked() {
                ui.close_dialog("highlight_rules");
            }
        });
    });
    if apply {
        session.log_keywords = format_highlight_rules(&session.highlight_editor);
        session.rebuild_rows();
        if session.numeric_viz() {
            session.rebuild_wave_from_log();
        }
    }
}
