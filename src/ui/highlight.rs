use cpui::Ui;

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
    ui.dialog("highlight_rules").title("高亮规则").children(|ui| {
        ui.text("日志行命中关键字时按规则颜色高亮（不区分大小写，按列表顺序取第一条匹配）。")
            .text_sm()
            .muted();
        let mut remove: Option<usize> = None;
        for index in 0..session.highlight_editor.len() {
            ui.row()
                .w_fill()
                .gap(6.0)
                .items_center()
                .children(|ui| {
                    ui.text("关键字").text_sm().muted();
                    if ui
                        .text_input(&mut session.highlight_editor[index].keyword)
                        .mono()
                        .w_fill()
                        .placeholder("要匹配的文字")
                        .changed()
                    {
                        apply = true;
                    }
                    ui.text("颜色").text_sm().muted();
                    let colors: Vec<(HighlightColor, &str)> = HighlightColor::ALL
                        .iter()
                        .map(|color| (*color, color.label()))
                        .collect();
                    if ui
                        .select(&mut session.highlight_editor[index].color, &colors)
                        .w(88)
                        .changed()
                    {
                        apply = true;
                    }
                    if ui.button("删除").small().clicked() {
                        remove = Some(index);
                    }
                });
        }
        if let Some(index) = remove {
            session.highlight_editor.remove(index);
            apply = true;
        }
        if session.highlight_editor.is_empty() {
            ui.text("暂无规则，点击下方“添加规则”创建").text_sm().muted();
        }
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            if ui.button("+ 添加规则").small().clicked() {
                session.highlight_editor.push(HighlightRule {
                    keyword: String::new(),
                    color: HighlightColor::Yellow,
                });
                apply = true;
            }
            ui.spacer();
            if ui.button("应用").small().clicked() {
                apply = true;
            }
            if ui.button("关闭").small().clicked() {
                ui.close_dialog("highlight_rules");
            }
        });
    });
    if apply {
        session.log_keywords = format_highlight_rules(&session.highlight_editor);
        session.rebuild_rows();
    }
}
