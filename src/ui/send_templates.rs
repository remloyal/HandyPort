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

/// 左侧列表按钮标题，过长时截断。
fn short_label(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return tr("未命名", "Untitled").to_string();
    }
    let mut chars = trimmed.chars();
    let head: String = chars.by_ref().take(8).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

pub(crate) fn send_templates_dialog_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    _history: &mut SendHistory,
    templates: &mut Vec<SendTemplate>,
    selected: &mut Option<usize>,
    dirty: &mut bool,
) {
    // 关闭后落盘修改并重置选择，下次打开重新选中首个模板
    if !ui.is_dialog_open("send_templates") {
        if *dirty {
            let _ = save_send_templates(templates);
            *dirty = false;
        }
        *selected = None;
        return;
    }
    if templates.is_empty() {
        *selected = None;
    } else if match *selected {
        Some(index) => index >= templates.len(),
        None => true,
    } {
        *selected = Some(0);
    }

    let mut select_idx: Option<usize> = None;
    let mut new_clicked = false;
    let mut save_clicked = false;
    let mut fill_clicked = false;
    let mut send_clicked = false;
    let mut delete_clicked = false;
    let mut close_clicked = false;
    let current = (*selected).filter(|index| *index < templates.len());

    ui.dialog("send_templates")
        .title(tr("发送模板", "Send Templates"))
        .children(|ui| {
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
            ui.separator();
            ui.row().w_fill().gap(10.0).items_start().children(|ui| {
                // 左侧模板列表
                ui.column().w(132.0).gap(4.0).children(|ui| {
                    ui.text(tr("模板列表", "Templates")).text_sm().muted();
                    if ui
                        .button(tr("+ 新建", "+ New"))
                        .small()
                        .w_fill()
                        .clicked()
                    {
                        new_clicked = true;
                    }
                    ui.scroll().w_fill().h(320.0).gap(4.0).children(|ui| {
                        for (index, template) in templates.iter().enumerate() {
                            let label = short_label(&template.name);
                            if ui
                                .button(label)
                                .small()
                                .w_fill()
                                .when(*selected == Some(index), |button| button.primary())
                                .tooltip(template_preview(template))
                                .clicked()
                            {
                                select_idx = Some(index);
                            }
                        }
                    });
                    ui.text(format!(
                        "{}{}{}",
                        tr("共 ", ""),
                        templates.len(),
                        tr(" 个", " total")
                    ))
                    .text_sm()
                    .muted();
                });
                // 右侧编辑区
                ui.column().w_fill().gap(6.0).children(|ui| {
                    if let Some(index) = current {
                        let template = &mut templates[index];
                        if ui
                            .text_input(&mut template.name)
                            .w_fill()
                            .placeholder(tr("模板名称", "Template name"))
                            .changed()
                        {
                            *dirty = true;
                        }
                        let total = template.items.len();
                        let enabled = template.items.iter().filter(|item| item.enabled).count();
                        ui.text(format!(
                            "{total} {} · {} {enabled} {} · {} {} {}",
                            tr("行", "rows"),
                            tr("启用", "enabled"),
                            tr("行", "rows"),
                            tr("已使用", "used"),
                            template.count,
                            tr("次", "times"),
                        ))
                        .text_sm()
                        .muted()
                        .w_fill()
                        .truncate();
                        ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                            if ui.button(tr("填入", "Fill")).small().clicked() {
                                fill_clicked = true;
                            }
                            if ui
                                .button(tr("发送", "Send"))
                                .small()
                                .primary()
                                .clicked()
                            {
                                send_clicked = true;
                            }
                            if ui.button(tr("保存", "Save")).small().clicked() {
                                save_clicked = true;
                            }
                            if ui.button(tr("删除", "Delete")).small().danger().clicked() {
                                delete_clicked = true;
                            }
                        });
                        let mut remove_item: Option<usize> = None;
                        let mut move_up_item: Option<usize> = None;
                        let mut move_down_item: Option<usize> = None;
                        let item_count = template.items.len();
                        for (item_index, item) in template.items.iter_mut().enumerate() {
                            let is_lua = item.kind == SendItemKind::Lua;
                            ui.column().w_fill().gap(4.0).children(|ui| {
                                ui.row().w_fill().gap(4.0).items_center().children(|ui| {
                                    let enabled_changed = ui
                                        .checkbox(&mut item.enabled, "")
                                        .tooltip(tr("启用该行", "Enable this row"))
                                        .changed();
                                    let kind_opts = [
                                        (SendItemKind::Text, tr("命令", "Command")),
                                        (SendItemKind::Lua, tr("Lua 脚本", "Lua Script")),
                                    ];
                                    let kind_changed = ui
                                        .select(&mut item.kind, &kind_opts)
                                        .w(88)
                                        .tooltip(tr("该行类型", "Row type"))
                                        .changed();
                                    let delay_changed = ui
                                        .number_input(&mut item.delay_ms, 0..=60_000)
                                        .no_steppers()
                                        .w(50)
                                        .tooltip(tr(
                                            "发送该行前等待毫秒",
                                            "Milliseconds to wait before sending this row",
                                        ))
                                        .changed();
                                    let repeat_changed = ui
                                        .number_input(&mut item.repeat, 1..=999)
                                        .no_steppers()
                                        .w(40)
                                        .tooltip(tr("重复次数", "Repeat count"))
                                        .changed();
                                    if enabled_changed
                                        || kind_changed
                                        || delay_changed
                                        || repeat_changed
                                    {
                                        *dirty = true;
                                    }
                                    if ui
                                        .button("↑")
                                        .small()
                                        .ghost()
                                        .disabled(item_index == 0)
                                        .tooltip(tr("上移该行", "Move row up"))
                                        .clicked()
                                    {
                                        move_up_item = Some(item_index);
                                    }
                                    if ui
                                        .button("↓")
                                        .small()
                                        .ghost()
                                        .disabled(item_index + 1 >= item_count)
                                        .tooltip(tr("下移该行", "Move row down"))
                                        .clicked()
                                    {
                                        move_down_item = Some(item_index);
                                    }
                                    if ui
                                        .button("×")
                                        .small()
                                        .ghost()
                                        .tooltip(tr("删除该行", "Delete row"))
                                        .clicked()
                                    {
                                        remove_item = Some(item_index);
                                    }
                                });
                                if ui
                                    .text_input(&mut item.description)
                                    .w_fill()
                                    .placeholder(tr("描述", "Desc"))
                                    .changed()
                                {
                                    *dirty = true;
                                }
                                if ui
                                    .textarea(&mut item.data)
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
                                    })
                                    .changed()
                                {
                                    *dirty = true;
                                }
                            });
                        }
                        if let Some(item_index) = move_up_item {
                            if item_index > 0 && item_index < template.items.len() {
                                template.items.swap(item_index, item_index - 1);
                                *dirty = true;
                            }
                        }
                        if let Some(item_index) = move_down_item {
                            if item_index + 1 < template.items.len() {
                                template.items.swap(item_index, item_index + 1);
                                *dirty = true;
                            }
                        }
                        if let Some(item_index) = remove_item {
                            if item_index < template.items.len() {
                                template.items.remove(item_index);
                                *dirty = true;
                            }
                        }
                        if template.items.is_empty() {
                            ui.text(tr(
                                "暂无发送行，点击下方添加",
                                "No rows yet; add one below",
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
                                template.items.push(SendTemplateItem::default());
                                *dirty = true;
                            }
                            if ui
                                .button(tr("+ 添加 Lua 脚本", "+ Add Lua Script"))
                                .small()
                                .clicked()
                            {
                                template.items.push(SendTemplateItem {
                                    kind: SendItemKind::Lua,
                                    ..Default::default()
                                });
                                *dirty = true;
                            }
                        });
                    } else {
                        ui.text(tr(
                            "暂无模板，点击左侧“新建”创建",
                            "No templates yet. Use \"New\" on the left.",
                        ))
                        .text_sm()
                        .muted();
                    }
                });
            });
            ui.separator();
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text(tr(
                    "切换或关闭时自动保存修改",
                    "Changes are saved on switch or close",
                ))
                .text_sm()
                .muted();
                ui.spacer();
                if ui.button(tr("关闭", "Close")).small().clicked() {
                    close_clicked = true;
                }
            });
        });

    if let Some(index) = select_idx {
        if index < templates.len() && *selected != Some(index) {
            // 切换前落盘已修改内容
            if *dirty {
                let _ = save_send_templates(templates);
                *dirty = false;
            }
            *selected = Some(index);
        }
    }
    if new_clicked {
        let base = tr("新模板", "New Template");
        let mut name = base.to_string();
        let mut suffix = 2;
        while templates.iter().any(|template| template.name == name) {
            name = format!("{base} {suffix}");
            suffix += 1;
        }
        let index = templates.len();
        templates.push(SendTemplate {
            name,
            content: String::new(),
            count: 0,
            items: vec![SendTemplateItem::default()],
        });
        *selected = Some(index);
        let _ = save_send_templates(templates);
        *dirty = false;
    }
    if save_clicked {
        if let Some(index) = current {
            if index < templates.len() {
                let template = &mut templates[index];
                template.content = template
                    .items
                    .first()
                    .map(|item| item.data.clone())
                    .unwrap_or_default();
                template.normalize();
                let _ = save_send_templates(templates);
                *dirty = false;
                session.toast = Some(tr("模板已保存", "Template saved").to_string());
            }
        }
    }
    let now_ms = Local::now().timestamp_millis();
    if fill_clicked {
        if let Some(index) = current {
            let next = templates[index].count.saturating_add(1);
            let first = templates[index]
                .items
                .iter()
                .find(|item| item.enabled)
                .cloned();
            if let Some(item) = first {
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
                            templates[index].count = next;
                            let _ = save_send_templates(templates);
                            *dirty = false;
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
    } else if send_clicked {
        if let Some(index) = current {
            let next = templates[index].count.saturating_add(1);
            let enabled: Vec<SendTemplateItem> = templates[index]
                .items
                .iter()
                .filter(|item| item.enabled)
                .cloned()
                .collect();
            if enabled.is_empty() {
                session.toast =
                    Some(tr("模板没有启用的发送行", "Template has no enabled rows").to_string());
            } else {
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
                            templates[index].count = next;
                            let _ = save_send_templates(templates);
                            *dirty = false;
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
    }
    if delete_clicked {
        if let Some(index) = current {
            if index < templates.len() {
                templates.remove(index);
                if templates.is_empty() {
                    *selected = None;
                } else {
                    *selected = Some(index.min(templates.len() - 1));
                }
                let _ = save_send_templates(templates);
                *dirty = false;
            }
        }
    }
    if close_clicked {
        if *dirty {
            let _ = save_send_templates(templates);
            *dirty = false;
        }
        ui.close_dialog("send_templates");
    }
}
