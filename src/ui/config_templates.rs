use cpui::Ui;

use crate::i18n::tr;
use crate::session::{Kind, Protocol, Session};
use crate::storage::{ConfigTemplate, SessionState, save_config_templates};

fn template_summary(template: &ConfigTemplate) -> String {
    let protocol = match template.state.protocol {
        Protocol::Raw => tr("原始数据", "Raw"),
        Protocol::ModbusRtu => "Modbus RTU",
        Protocol::Custom => tr("自定义解析", "Custom Parse"),
    };
    let kind = match template.state.kind {
        Kind::Com => tr("串口", "COM"),
        Kind::Net => tr("网络", "Network"),
        Kind::Hid => "HID",
    };
    let base = format!("{protocol} · {kind}");
    if template.commands.is_empty() {
        base
    } else {
        format!(
            "{base} · {}{}",
            template.commands.len(),
            tr(" 条命令", " cmds")
        )
    }
}

fn parse_edit_commands(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (name, payload) = line.split_once('=')?;
            let name = name.trim();
            if name.is_empty() {
                return None;
            }
            Some((name.to_string(), payload.trim().to_string()))
        })
        .collect()
}

pub(crate) fn config_templates_dialog_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    templates: &mut Vec<ConfigTemplate>,
    save_name: &mut String,
    commands: &mut Vec<(String, String)>,
    edit_original: &mut Option<String>,
    edit_name: &mut String,
    edit_script: &mut String,
    edit_commands: &mut String,
) {
    if !ui.is_dialog_open("config_templates") {
        return;
    }
    let mut persist = false;
    let mut apply_idx: Option<usize> = None;
    let mut edit_idx: Option<usize> = None;
    let mut remove_idx: Option<usize> = None;
    let mut save_editor = false;
    let mut clear_editor = false;
    ui.dialog("config_templates")
        .title(tr("配置模板", "Config Templates"))
        .children(|ui| {
            ui.text(tr(
                "保存当前会话的连接、显示、自定义解析、Modbus 与可视化等设置；应用模板时保留当前会话标题。",
                "Save the current session's connection, display, custom parser, Modbus and visualization settings; applying a template keeps the current session title.",
            ))
            .text_sm()
            .muted();
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text_input(save_name)
                    .w_fill()
                    .placeholder(tr("模板名称", "Template name"));
                if ui.button(tr("保存当前", "Save Current")).small().clicked() {
                    let trimmed = save_name.trim();
                    let template_name = if trimmed.is_empty() {
                        tr("未命名", "Untitled").to_string()
                    } else {
                        trimmed.to_string()
                    };
                    let state = session.to_state();
                    if let Some(existing) = templates.iter_mut().find(|t| t.name == template_name) {
                        existing.state = state;
                        existing.commands = commands.clone();
                    } else {
                        templates.push(ConfigTemplate {
                            name: template_name,
                            state,
                            commands: commands.clone(),
                        });
                    }
                    save_name.clear();
                    persist = true;
                    session.toast = Some(tr("模板已保存", "Template saved").to_string());
                }
            });
            ui.separator();
            ui.text(tr("编辑模板", "Edit Template")).text_sm().muted();
            ui.text_input(edit_name)
                .w_fill()
                .placeholder(tr("模板名称", "Template name"));
            ui.textarea(edit_script)
                .mono()
                .w_fill()
                .multiline(4)
                .placeholder(tr("-- Lua 脚本...", "-- Lua script..."));
            ui.textarea(edit_commands)
                .mono()
                .w_fill()
                .multiline(3)
                .placeholder(tr("名称=内容，每行一条", "Name=content, one per line"));
            ui.text(tr(
                "快捷命令格式：名称=内容，每行一条",
                "Quick command format: Name=content, one per line",
            ))
            .text_sm()
            .muted();
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui
                    .button(tr("保存模板", "Save Template"))
                    .small()
                    .primary()
                    .clicked()
                {
                    save_editor = true;
                }
                if ui.button(tr("清空", "Clear")).small().clicked() {
                    clear_editor = true;
                }
            });
            ui.separator();
            if templates.is_empty() {
                ui.text(tr("暂无模板", "No templates yet")).text_sm().muted();
            }
            let summaries: Vec<String> = templates.iter().map(template_summary).collect();
            for index in 0..templates.len() {
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    ui.text(&templates[index].name)
                        .text_sm()
                        .w_fill()
                        .truncate();
                    ui.text(&summaries[index])
                        .text_sm()
                        .muted()
                        .truncate();
                    if ui.button(tr("应用", "Apply")).small().clicked() {
                        apply_idx = Some(index);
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
                    ui.close_dialog("config_templates");
                }
            });
        });
    if save_editor {
        let template_name = edit_name.trim().to_string();
        if template_name.is_empty() {
            session.toast =
                Some(tr("模板名称不能为空", "Template name cannot be empty").to_string());
        } else {
            let parsed = parse_edit_commands(edit_commands);
            let position = edit_original
                .as_ref()
                .and_then(|original| templates.iter().position(|t| &t.name == original))
                .or_else(|| templates.iter().position(|t| t.name == template_name));
            if let Some(index) = position {
                let existing = &mut templates[index];
                existing.name = template_name;
                existing.state.script_source = edit_script.clone();
                existing.state.script_enabled = !edit_script.trim().is_empty();
                existing.commands = parsed;
            } else {
                let mut state = SessionState::default();
                state.script_source = edit_script.clone();
                state.script_enabled = !edit_script.trim().is_empty();
                templates.push(ConfigTemplate {
                    name: template_name,
                    state,
                    commands: parsed,
                });
            }
            edit_original.take();
            edit_name.clear();
            edit_script.clear();
            edit_commands.clear();
            persist = true;
            session.toast = Some(tr("模板已保存", "Template saved").to_string());
        }
    }
    if clear_editor {
        edit_original.take();
        edit_name.clear();
        edit_script.clear();
        edit_commands.clear();
    }
    if let Some(index) = edit_idx {
        if let Some(template) = templates.get(index) {
            *edit_original = Some(template.name.clone());
            *edit_name = template.name.clone();
            *edit_script = template.state.script_source.clone();
            *edit_commands = template
                .commands
                .iter()
                .map(|(name, payload)| format!("{name}={payload}"))
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
    if let Some(index) = apply_idx {
        if let Some(template) = templates.get(index) {
            let template_name = template.name.clone();
            let template_commands = template.commands.clone();
            session.apply_template(&template.state);
            *commands = template_commands;
            let _ = crate::storage::save_commands(commands);
            session.toast = Some(format!(
                "{} {template_name}",
                tr("已应用模板", "Applied template")
            ));
            ui.close_dialog("config_templates");
        }
    }
    if let Some(index) = remove_idx {
        if index < templates.len() {
            templates.remove(index);
            persist = true;
        }
    }
    if persist {
        let _ = save_config_templates(templates);
    }
}
