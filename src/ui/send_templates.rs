use chrono::Local;
use cpui::Ui;

use crate::i18n::tr;
use crate::session::Session;
use crate::storage::{
    SendHistory, SendItemKind, SendTemplate, SendTemplateItem, save_send_templates,
};
use crate::template_script::{TemplateVars, run_template_script};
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

fn clear_editor(
    edit_original: &mut Option<String>,
    edit_name: &mut String,
    edit_items: &mut Vec<SendTemplateItem>,
) {
    edit_name.clear();
    edit_items.clear();
    *edit_original = None;
}

pub(crate) fn send_templates_dialog_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    _history: &mut SendHistory,
    templates: &mut Vec<SendTemplate>,
    edit_name: &mut String,
    edit_items: &mut Vec<SendTemplateItem>,
    edit_original: &mut Option<String>,
    editing: &mut bool,
) {
    // 关闭后重置视图，下次打开回到列表页
    if !ui.is_dialog_open("send_templates") {
        *editing = false;
        return;
    }
    let mut persist = false;
    let mut fill_idx: Option<usize> = None;
    let mut send_idx: Option<usize> = None;
    let mut edit_idx: Option<usize> = None;
    let mut remove_idx: Option<usize> = None;
    let mut save_editor = false;
    let rows: Vec<(String, String)> = templates
        .iter()
        .map(|t| (t.name.clone(), template_preview(t)))
        .collect();
    ui.dialog("send_templates")
        .title(tr("发送模板", "Send Templates"))
        .children(|ui| {
            if !*editing {
                // 列表视图
                ui.text(tr(
                    "每行支持命令或 Lua 脚本，可设延时与重复；点击模板可填入或发送。",
                    "Each row can be a Command or Lua Script with delay and repeat; click a template to fill or send.",
                ))
                .text_sm()
                .muted()
                .tooltip(tr(
                    "命令变量：{{date}} {{time}} {{datetime}} {{timestamp}} {{ms}} {{count}}\nLua 行：可多次 send(...) 或 return 字符串；可用 count/date/time/datetime/timestamp/ms\n延时：发送该行前等待的毫秒数",
                    "Command variables: {{date}} {{time}} {{datetime}} {{timestamp}} {{ms}} {{count}}\nLua rows: call send(...) or return a string; globals count/date/time/datetime/timestamp/ms\nDelay: wait in ms before sending that row",
                ));
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    if ui
                        .button(tr("+ 新建模板", "+ New Template"))
                        .small()
                        .clicked()
                    {
                        clear_editor(edit_original, edit_name, edit_items);
                        edit_items.push(SendTemplateItem::default());
                        *editing = true;
                    }
                    ui.spacer();
                    if ui.button(tr("关闭", "Close")).small().clicked() {
                        ui.close_dialog("send_templates");
                    }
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
                        if ui.button(tr("发送", "Send")).small().primary().clicked() {
                            send_idx = Some(index);
                        }
                        let more = ui
                            .button("⋯")
                            .small()
                            .ghost()
                            .tooltip(tr("更多操作", "More actions"))
                            .response();
                        let _ = ui.popover(&more).children(|ui| {
                            if ui.menu_item(tr("编辑", "Edit")).clicked() {
                                edit_idx = Some(index);
                            }
                            if ui
                                .menu_item(tr("删除", "Delete"))
                                .danger()
                                .clicked()
                            {
                                remove_idx = Some(index);
                            }
                        });
                    });
                }
            } else {
                // 编辑视图
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    if ui
                        .button(tr("← 返回列表", "← Back"))
                        .small()
                        .clicked()
                    {
                        clear_editor(edit_original, edit_name, edit_items);
                        *editing = false;
                    }
                    ui.text(if edit_original.is_some() {
                        tr("编辑模板", "Edit Template")
                    } else {
                        tr("新建模板", "New Template")
                    })
                    .text_sm()
                    .muted();
                    ui.spacer();
                    if ui
                        .button(tr("保存模板", "Save Template"))
                        .small()
                        .primary()
                        .clicked()
                    {
                        save_editor = true;
                    }
                });
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text(tr("名称", "Name")).text_sm().muted();
                    ui.text_input(edit_name)
                        .w_fill()
                        .placeholder(tr("模板名称", "Template name"));
                });
                ui.row().w_fill().gap(4.0).items_center().children(|ui| {
                    ui.text(tr("启用", "On")).text_sm().muted().w(20);
                    ui.text(tr("类型", "Type")).text_sm().muted().w(96);
                    ui.text(tr("延时", "Delay")).text_sm().muted().w(56);
                    ui.text(tr("重复", "Repeat")).text_sm().muted().w(44);
                    ui.text(tr("描述", "Desc")).text_sm().muted().w_fill();
                    ui.text("").text_sm().w(26);
                    ui.text("").text_sm().w(26);
                    ui.text("").text_sm().w(26);
                });
                let mut remove_item: Option<usize> = None;
                let mut move_up_item: Option<usize> = None;
                let mut move_down_item: Option<usize> = None;
                let item_count = edit_items.len();
                for (index, item) in edit_items.iter_mut().enumerate() {
                    let is_lua = item.kind == SendItemKind::Lua;
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.row().w_fill().gap(4.0).items_center().children(|ui| {
                            ui.checkbox(&mut item.enabled, "")
                                .tooltip(tr("启用该行", "Enable this row"));
                            let kind_opts = [
                                (SendItemKind::Text, tr("命令", "Command")),
                                (SendItemKind::Lua, tr("Lua 脚本", "Lua Script")),
                            ];
                            ui.select(&mut item.kind, &kind_opts)
                                .w(96)
                                .tooltip(tr("该行类型", "Row type"));
                            ui.number_input(&mut item.delay_ms, 0..=60_000)
                                .no_steppers()
                                .w(56)
                                .tooltip(tr(
                                    "发送该行前等待毫秒",
                                    "Milliseconds to wait before sending this row",
                                ));
                            ui.number_input(&mut item.repeat, 1..=999)
                                .no_steppers()
                                .w(44)
                                .tooltip(tr("重复次数", "Repeat count"));
                            ui.text_input(&mut item.description)
                                .w_fill()
                                .placeholder(tr("描述", "Desc"));
                            if ui
                                .button("↑")
                                .small()
                                .ghost()
                                .disabled(index == 0)
                                .tooltip(tr("上移该行", "Move row up"))
                                .clicked()
                            {
                                move_up_item = Some(index);
                            }
                            if ui
                                .button("↓")
                                .small()
                                .ghost()
                                .disabled(index + 1 >= item_count)
                                .tooltip(tr("下移该行", "Move row down"))
                                .clicked()
                            {
                                move_down_item = Some(index);
                            }
                            if ui
                                .button("×")
                                .small()
                                .ghost()
                                .tooltip(tr("删除该行", "Delete row"))
                                .clicked()
                            {
                                remove_item = Some(index);
                            }
                        });
                        ui.textarea(&mut item.data)
                            .mono()
                            .w_fill()
                            .multiline(if is_lua { 3 } else { 2 })
                            .placeholder(if is_lua {
                                tr(
                                    "send(\"AT+...\")\n-- 可用 count/date/time/datetime/timestamp/ms",
                                    "send(\"AT+...\")\n-- available: count/date/time/datetime/timestamp/ms",
                                )
                            } else {
                                tr("内容或变量", "Content or variable")
                            });
                    });
                }
                if let Some(index) = move_up_item {
                    if index > 0 && index < edit_items.len() {
                        edit_items.swap(index, index - 1);
                    }
                }
                if let Some(index) = move_down_item {
                    if index + 1 < edit_items.len() {
                        edit_items.swap(index, index + 1);
                    }
                }
                if let Some(index) = remove_item {
                    if index < edit_items.len() {
                        edit_items.remove(index);
                    }
                }
                if edit_items.is_empty() {
                    ui.text(tr(
                        "暂无发送行，点击下方“添加命令”或“添加 Lua 脚本”创建",
                        "No rows yet; click \"Add Command\" or \"Add Lua Script\" below",
                    ))
                    .text_sm()
                    .muted();
                }
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    if ui
                        .button(tr("+ 添加命令", "+ Add Command"))
                        .small()
                        .clicked()
                    {
                        edit_items.push(SendTemplateItem::default());
                    }
                    if ui
                        .button(tr("+ 添加 Lua 脚本", "+ Add Lua Script"))
                        .small()
                        .clicked()
                    {
                        edit_items.push(SendTemplateItem {
                            kind: SendItemKind::Lua,
                            ..Default::default()
                        });
                    }
                });
            }
        });
    if save_editor {
        let template_name = edit_name.trim().to_string();
        if template_name.is_empty() {
            session.toast =
                Some(tr("模板名称不能为空", "Template name cannot be empty").to_string());
        } else {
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
            clear_editor(edit_original, edit_name, edit_items);
            *editing = false;
            persist = true;
            session.toast = Some(tr("模板已保存", "Template saved").to_string());
        }
    }
    let now_ms = Local::now().timestamp_millis();
    if let Some(index) = fill_idx {
        if let Some(template) = templates.get_mut(index) {
            let first = template
                .items
                .iter()
                .find(|item| item.enabled)
                .cloned();
            if let Some(item) = first {
                let next = template.count.saturating_add(1);
                let result = match item.kind {
                    SendItemKind::Text => {
                        Ok(vec![expand_send_template(&item.data, next, now_ms)])
                    }
                    SendItemKind::Lua => run_template_script(
                        &item.data,
                        &TemplateVars {
                            count: next,
                            now_ms,
                        },
                    ),
                };
                match result {
                    Ok(outputs) => {
                        if let Some(first_text) = outputs.into_iter().next() {
                            template.count = next;
                            persist = true;
                            session.send_text = first_text;
                            session.send_hex = false;
                            session.send_error = None;
                            session.history_index = 0;
                            ui.close_dialog("send_templates");
                        } else {
                            session.toast = Some(
                                tr("脚本没有输出内容", "Script produced no output").to_string(),
                            );
                        }
                    }
                    Err(e) => {
                        session.toast =
                            Some(format!("{}: {e}", tr("脚本错误", "Script error")));
                    }
                }
            } else {
                session.toast =
                    Some(tr("模板没有启用的发送行", "Template has no enabled rows").to_string());
            }
        }
    } else if let Some(index) = send_idx {
        if let Some(template) = templates.get_mut(index) {
            let enabled: Vec<SendTemplateItem> =
                template.items.iter().filter(|item| item.enabled).cloned().collect();
            if enabled.is_empty() {
                session.toast =
                    Some(tr("模板没有启用的发送行", "Template has no enabled rows").to_string());
            } else {
                let next = template.count.saturating_add(1);
                let mut jobs: Vec<(String, u32, u32)> = Vec::new();
                let mut script_error: Option<String> = None;
                for item in &enabled {
                    let repeat = item.repeat.max(1);
                    match item.kind {
                        SendItemKind::Text => {
                            let expanded = expand_send_template(&item.data, next, now_ms);
                            jobs.push((expanded, item.delay_ms, repeat));
                        }
                        SendItemKind::Lua => {
                            match run_template_script(
                                &item.data,
                                &TemplateVars {
                                    count: next,
                                    now_ms,
                                },
                            ) {
                                Ok(outputs) => {
                                    for (idx, output) in outputs.into_iter().enumerate() {
                                        let delay = if idx == 0 { item.delay_ms } else { 0 };
                                        jobs.push((output, delay, repeat));
                                    }
                                }
                                Err(e) => {
                                    script_error = Some(format!(
                                        "{}: {e}",
                                        tr("脚本错误", "Script error")
                                    ));
                                    break;
                                }
                            }
                        }
                    }
                }
                if let Some(e) = script_error {
                    session.toast = Some(e);
                } else {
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
            *editing = true;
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
