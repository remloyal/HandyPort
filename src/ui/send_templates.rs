use chrono::Local;
use cpui::Ui;

use crate::i18n::tr;
use crate::session::Session;
use crate::storage::{SendHistory, SendTemplate, SendTemplateItem, save_send_templates};
use crate::text_utils::expand_send_template;

fn content_preview(content: &str) -> String {
    let mut label = content.replace(['\r', '\n'], " ");
    if label.chars().count() > 48 {
        label = label.chars().take(45).collect::<String>() + "…";
    }
    label
}

fn template_preview(template: &SendTemplate) -> String {
    let first = template
        .items
        .first()
        .map(|item| item.data.as_str())
        .unwrap_or(template.content.as_str());
    let mut label = content_preview(first);
    if template.items.len() > 1 {
        label.push_str(&format!(
            " {} {} {}",
            tr("等", "("),
            template.items.len(),
            tr("行", "rows)")
        ));
    }
    label
}

pub(crate) fn send_templates_dialog_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    _history: &mut SendHistory,
    templates: &mut Vec<SendTemplate>,
    edit_name: &mut String,
    edit_items: &mut Vec<SendTemplateItem>,
    edit_original: &mut Option<String>,
) {
    if !ui.is_dialog_open("send_templates") {
        return;
    }
    let mut persist = false;
    let mut fill_idx: Option<usize> = None;
    let mut send_idx: Option<usize> = None;
    let mut edit_idx: Option<usize> = None;
    let mut remove_idx: Option<usize> = None;
    let rows: Vec<(String, String)> = templates
        .iter()
        .map(|t| (t.name.clone(), template_preview(t)))
        .collect();
    ui.dialog("send_templates")
        .title(tr("发送模板", "Send Templates"))
        .children(|ui| {
            ui.text(tr(
                "每行一条发送内容，可启用、设置重复次数；支持变量 {{date}} {{time}} {{datetime}} {{timestamp}} {{ms}} {{count}}。延时为发送该行前等待的毫秒数。",
                "Each row is a send item with enable and repeat count; supports variables {{date}} {{time}} {{datetime}} {{timestamp}} {{ms}} {{count}}. Delay is the wait in ms before sending that row.",
            ))
            .text_sm()
            .muted();
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text(tr("名称", "Name")).text_sm().muted();
                ui.text_input(edit_name)
                    .w_fill()
                    .placeholder(tr("模板名称", "Template name"));
            });
            ui.row().w_fill().gap(4.0).items_center().children(|ui| {
                ui.text(tr("启用", "On")).text_sm().muted().w(20);
                ui.text(tr("延时", "Delay")).text_sm().muted().w(56);
                ui.text(tr("数据", "Data")).text_sm().muted().w_fill();
                ui.text(tr("重复", "Repeat")).text_sm().muted().w(44);
                ui.text(tr("描述", "Desc")).text_sm().muted().w(78);
                ui.text("").text_sm().w(26);
            });
            let mut remove_item: Option<usize> = None;
            for (index, item) in edit_items.iter_mut().enumerate() {
                ui.row().w_fill().gap(4.0).items_center().children(|ui| {
                    ui.checkbox(&mut item.enabled, "")
                        .tooltip(tr("启用该行", "Enable this row"));
                    ui.number_input(&mut item.delay_ms, 0..=60_000)
                        .no_steppers()
                        .w(56)
                        .tooltip(tr(
                            "发送该行前等待毫秒",
                            "Milliseconds to wait before sending this row",
                        ));
                    ui.text_input(&mut item.data)
                        .mono()
                        .w_fill()
                        .placeholder(tr("内容或变量", "Content or variable"));
                    ui.number_input(&mut item.repeat, 1..=999)
                        .no_steppers()
                        .w(44)
                        .tooltip(tr("重复次数", "Repeat count"));
                    ui.text_input(&mut item.description)
                        .w(78)
                        .placeholder(tr("描述", "Desc"));
                    if ui
                        .button("×")
                        .small()
                        .tooltip(tr("删除该行", "Delete row"))
                        .clicked()
                    {
                        remove_item = Some(index);
                    }
                });
            }
            if let Some(index) = remove_item {
                edit_items.remove(index);
            }
            if edit_items.is_empty() {
                ui.text(tr(
                    "暂无发送行，点击“+ 添加行”创建",
                    "No rows yet; click \"+ Add Row\" to add one",
                ))
                .text_sm()
                .muted();
            }
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui.button(tr("+ 添加行", "+ Add Row")).small().clicked() {
                    edit_items.push(SendTemplateItem::default());
                }
                if ui
                    .button(tr("保存模板", "Save Template"))
                    .small()
                    .primary()
                    .clicked()
                {
                    let template_name = edit_name.trim().to_string();
                    if !template_name.is_empty() {
                        let content = edit_items
                            .first()
                            .map(|item| item.data.clone())
                            .unwrap_or_default();
                        let items = edit_items.clone();
                        let position = edit_original
                            .as_ref()
                            .and_then(|original| templates.iter().position(|t| &t.name == original))
                            .or_else(|| templates.iter().position(|t| t.name == template_name));
                        if let Some(index) = position {
                            let existing = &mut templates[index];
                            existing.name = template_name;
                            existing.content = content;
                            existing.items = items;
                            existing.normalize();
                        } else {
                            let mut template = SendTemplate {
                                name: template_name,
                                content,
                                count: 0,
                                items,
                            };
                            template.normalize();
                            templates.push(template);
                        }
                        edit_name.clear();
                        edit_items.clear();
                        *edit_original = None;
                        persist = true;
                        session.toast = Some(tr("模板已保存", "Template saved").to_string());
                    }
                }
                if ui.button(tr("清空", "Clear")).small().clicked() {
                    edit_name.clear();
                    edit_items.clear();
                    *edit_original = None;
                }
                ui.spacer();
                ui.text(tr(
                    "同名模板会覆盖并保留使用次数",
                    "Saving an existing name replaces it and keeps its usage count",
                ))
                .text_sm()
                .muted();
            });
            ui.separator();
            if rows.is_empty() {
                ui.text(tr("暂无模板", "No templates yet")).text_sm().muted();
            }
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
                    if ui.button(tr("编辑", "Edit")).small().clicked() {
                        edit_idx = Some(index);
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
    if let Some(index) = fill_idx {
        if let Some(template) = templates.get_mut(index) {
            let first = template
                .items
                .iter()
                .find(|item| item.enabled)
                .map(|item| item.data.clone());
            if let Some(data) = first {
                let next = template.count.saturating_add(1);
                let expanded = expand_send_template(&data, next, now_ms);
                template.count = next;
                persist = true;
                session.send_text = expanded;
                session.send_hex = false;
                session.send_error = None;
                session.history_index = 0;
                ui.close_dialog("send_templates");
            } else {
                session.toast =
                    Some(tr("模板没有启用的发送行", "Template has no enabled rows").to_string());
            }
        }
    } else if let Some(index) = send_idx {
        if let Some(template) = templates.get_mut(index) {
            let enabled: Vec<&SendTemplateItem> =
                template.items.iter().filter(|item| item.enabled).collect();
            if enabled.is_empty() {
                session.toast =
                    Some(tr("模板没有启用的发送行", "Template has no enabled rows").to_string());
            } else {
                let next = template.count.saturating_add(1);
                let jobs: Vec<(String, u32, u32)> = enabled
                    .into_iter()
                    .map(|item| {
                        (
                            expand_send_template(&item.data, next, now_ms),
                            item.delay_ms,
                            item.repeat.max(1),
                        )
                    })
                    .collect();
                match session.queue_template_items(&jobs) {
                    Ok(count) => {
                        template.count = next;
                        persist = true;
                        session.toast = Some(format!(
                            "{}: {count} {}",
                            tr("模板已加入发送队列", "Template queued"),
                            tr("条", "items")
                        ));
                        ui.close_dialog("send_templates");
                    }
                    Err(e) => {
                        session.toast = Some(e);
                    }
                }
            }
        }
    } else if let Some(index) = edit_idx {
        if let Some(template) = templates.get(index) {
            *edit_original = Some(template.name.clone());
            *edit_name = template.name.clone();
            *edit_items = template.items.clone();
            if edit_items.is_empty() {
                if !template.content.trim().is_empty() {
                    edit_items.push(SendTemplateItem {
                        data: template.content.clone(),
                        ..Default::default()
                    });
                } else {
                    edit_items.push(SendTemplateItem::default());
                }
            }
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
