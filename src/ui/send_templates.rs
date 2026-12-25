use chrono::Local;
use cpui::Ui;

use crate::i18n::tr;
use crate::session::Session;
use crate::storage::{SendHistory, SendTemplate, save_send_templates};
use crate::text_utils::expand_send_template;

fn content_preview(content: &str) -> String {
    let mut label = content.replace(['\r', '\n'], " ");
    if label.chars().count() > 48 {
        label = label.chars().take(45).collect::<String>() + "…";
    }
    label
}

pub(crate) fn send_templates_dialog_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    history: &mut SendHistory,
    templates: &mut Vec<SendTemplate>,
    edit_name: &mut String,
    edit_content: &mut String,
) {
    if !ui.is_dialog_open("send_templates") {
        return;
    }
    let mut persist = false;
    let mut fill_idx: Option<usize> = None;
    let mut send_idx: Option<usize> = None;
    let mut remove_idx: Option<usize> = None;
    ui.dialog("send_templates")
        .title(tr("发送模板", "Send Templates"))
        .children(|ui| {
            ui.text(tr(
                "支持变量：{{date}} {{time}} {{datetime}} {{timestamp}} {{ms}} {{count}}；填入/发送时自动展开并累计使用次数。",
                "Variables: {{date}} {{time}} {{datetime}} {{timestamp}} {{ms}} {{count}}; expanded on fill/send and usage count is incremented.",
            ))
            .text_sm()
            .muted();
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text(tr("名称", "Name")).text_sm().muted();
                ui.text_input(edit_name)
                    .w_fill()
                    .placeholder(tr("模板名称", "Template name"));
            });
            ui.textarea(edit_content)
                .mono()
                .w_fill()
                .multiline(3)
                .placeholder(tr(
                    "例如：AT+TEMP? {{datetime}}",
                    "e.g. AT+TEMP? {{datetime}}",
                ));
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui
                    .button(tr("保存模板", "Save Template"))
                    .small()
                    .primary()
                    .clicked()
                {
                    let template_name = edit_name.trim().to_string();
                    if !template_name.is_empty() {
                        let content = edit_content.clone();
                        if let Some(existing) =
                            templates.iter_mut().find(|t| t.name == template_name)
                        {
                            existing.content = content;
                        } else {
                            templates.push(SendTemplate {
                                name: template_name,
                                content,
                                count: 0,
                            });
                        }
                        edit_name.clear();
                        edit_content.clear();
                        persist = true;
                        session.toast = Some(tr("模板已保存", "Template saved").to_string());
                    }
                }
                if ui.button(tr("清空", "Clear")).small().clicked() {
                    edit_name.clear();
                    edit_content.clear();
                }
                ui.spacer();
                ui.text(tr(
                    "同名模板会覆盖内容并保留使用次数",
                    "Saving an existing name replaces content and keeps its usage count",
                ))
                .text_sm()
                .muted();
            });
            ui.separator();
            if templates.is_empty() {
                ui.text(tr("暂无模板", "No templates yet")).text_sm().muted();
            }
            let rows: Vec<(String, String)> = templates
                .iter()
                .map(|t| (t.name.clone(), content_preview(&t.content)))
                .collect();
            for (index, (name, preview)) in rows.iter().enumerate() {
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    ui.column().w_fill().gap(2.0).children(|ui| {
                        ui.text(name).text_sm().w_fill().truncate();
                        ui.text(preview)
                            .mono()
                            .text_sm()
                            .muted()
                            .w_fill()
                            .truncate();
                    });
                    if ui.button(tr("填入", "Fill")).small().clicked() {
                        fill_idx = Some(index);
                    }
                    if ui.button(tr("发送", "Send")).small().clicked() {
                        send_idx = Some(index);
                    }
                    if ui.button(tr("删除", "Delete")).small().clicked() {
                        remove_idx = Some(index);
                    }
                });
            }
            ui.row().w_fill().justify_end().children(|ui| {
                if ui.button(tr("关闭", "Close")).small().clicked() {
                    ui.close_dialog("send_templates");
                }
            });
        });
    let now_ms = Local::now().timestamp_millis();
    let action = fill_idx
        .map(|index| (index, false))
        .or(send_idx.map(|index| (index, true)));
    if let Some((index, send)) = action {
        if let Some(template) = templates.get_mut(index) {
            let next = template.count.saturating_add(1);
            let expanded = expand_send_template(&template.content, next, now_ms);
            template.count = next;
            persist = true;
            session.send_text = expanded.clone();
            session.send_hex = false;
            session.send_error = None;
            session.history_index = 0;
            if send && session.send_current() {
                history.record(&expanded);
                session.history_index = 0;
            }
            ui.close_dialog("send_templates");
        }
    }
    if let Some(index) = remove_idx {
        if index < templates.len() {
            templates.remove(index);
            persist = true;
        }
    }
    if persist {
        let _ = save_send_templates(templates);
    }
}
