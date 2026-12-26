use cpui::Ui;

use crate::i18n::tr;
use crate::session::{Kind, Protocol, Session};
use crate::storage::{ConfigTemplate, QuickCommand, SessionState, save_config_templates};
use crate::ui::selection_background;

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

/// 解析编辑框中的快捷命令：`分组/名称=内容`（分组可省略）。
fn parse_edit_commands(text: &str) -> Vec<QuickCommand> {
    text.lines()
        .filter_map(|line| {
            let (left, payload) = line.split_once('=')?;
            let (group, name) = match left.split_once('/') {
                Some((group, name)) => (group.trim(), name.trim()),
                None => ("", left.trim()),
            };
            if name.is_empty() {
                return None;
            }
            Some(QuickCommand {
                group: group.to_string(),
                name: name.to_string(),
                payload: payload.trim().to_string(),
            })
        })
        .collect()
}

/// 快捷命令转编辑文本：分组非空时写成 `分组/名称=内容`。
fn format_edit_commands(commands: &[QuickCommand]) -> String {
    commands
        .iter()
        .map(|command| {
            if command.group.is_empty() {
                format!("{}={}", command.name, command.payload)
            } else {
                format!("{}/{}={}", command.group, command.name, command.payload)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn config_templates_dialog_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    templates: &mut Vec<ConfigTemplate>,
    save_name: &mut String,
    commands: &mut Vec<QuickCommand>,
    selected: &mut Option<usize>,
    edit_commands: &mut String,
    tab: &mut u8,
    dirty: &mut bool,
) {
    // 关闭后保存未落盘修改并重置选择，下次打开重新选中首个模板
    if !ui.is_dialog_open("config_templates") {
        if *dirty {
            let _ = save_config_templates(templates);
            *dirty = false;
        }
        *selected = None;
        return;
    }
    if templates.is_empty() {
        *selected = None;
        edit_commands.clear();
    } else if match *selected {
        Some(index) => index >= templates.len(),
        None => true,
    } {
        *selected = Some(0);
        *edit_commands = format_edit_commands(&templates[0].commands);
    }

    let mut select_idx: Option<usize> = None;
    let mut new_clicked = false;
    let mut save_current_clicked = false;
    let mut save_clicked = false;
    let mut apply_idx: Option<usize> = None;
    let mut delete_idx: Option<usize> = None;
    let mut close_clicked = false;
    let current = (*selected).filter(|index| *index < templates.len());
    let theme = ui.theme();

    ui.dialog("config_templates")
        .title(tr("配置模板", "Config Templates"))
        .children(|ui| {
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text_input(save_name)
                    .w_fill()
                    .placeholder(tr(
                        "输入名称，把当前会话保存为模板",
                        "Enter a name to save the current session as a template",
                    ));
                if ui
                    .button(tr("保存当前", "Save Current"))
                    .small()
                    .tooltip(tr(
                        "保存当前会话的连接、显示、脚本与快捷命令；应用模板会先关闭当前连接",
                        "Save the current session's connection, display, script and quick commands; applying closes the current connection first",
                    ))
                    .clicked()
                {
                    save_current_clicked = true;
                }
            });
            ui.row().w_fill().gap(12.0).items_start().children(|ui| {
                // 左侧模板列表
                ui.column().w(150.0).gap(6.0).children(|ui| {
                    ui.row().w_fill().items_center().children(|ui| {
                        ui.text(tr("模板", "Templates")).text_sm().muted();
                        ui.spacer();
                        if ui
                            .button("+")
                            .small()
                            .ghost()
                            .tooltip(tr("新建模板", "New Template"))
                            .clicked()
                        {
                            new_clicked = true;
                        }
                    });
                    let list_h = (templates.len() as f32 * 46.0).clamp(96.0, 260.0);
                    ui.column()
                        .w_fill()
                        .p(4.0)
                        .bg(theme.background.mix(theme.muted, 0.25))
                        .border(1, theme.border)
                        .rounded_sm()
                        .children(|ui| {
                            ui.scroll().w_fill().h(list_h).gap(2.0).children(|ui| {
                                for (index, template) in templates.iter().enumerate() {
                                    let selected = *selected == Some(index);
                                    let (_, response) = ui
                                        .row()
                                        .w_fill()
                                        .px(6.0)
                                        .py(5.0)
                                        .rounded_sm()
                                        .when(selected, |row| {
                                            row.bg(selection_background(&theme))
                                                .border(1, theme.accent)
                                        })
                                        .when(!selected, |row| {
                                            row.hover(|s| {
                                                s.bg(theme.background.mix(theme.muted, 0.35))
                                            })
                                        })
                                        .children_with_response(|ui| {
                                            ui.column().w_fill().gap(1.0).children(|ui| {
                                                ui.text(&template.name)
                                                    .text_sm()
                                                    .w_fill()
                                                    .truncate();
                                                ui.text(template_summary(template))
                                                    .text_sm()
                                                    .muted()
                                                    .w_fill()
                                                    .truncate();
                                            });
                                        });
                                    if response.clicked() {
                                        select_idx = Some(index);
                                    }
                                }
                            });
                        });
                    ui.text(format!(
                        "{} {}",
                        templates.len(),
                        tr("个模板", "templates")
                    ))
                    .text_sm()
                    .muted();
                });
                // 右侧编辑区
                ui.column().w_fill().gap(6.0).children(|ui| {
                    if let Some(index) = current {
                        if ui
                            .text_input(&mut templates[index].name)
                            .w_fill()
                            .placeholder(tr("模板名称", "Template name"))
                            .changed()
                        {
                            *dirty = true;
                        }
                        let summary = template_summary(&templates[index]);
                        ui.text(summary).text_sm().muted().w_fill().truncate();
                        let _ = ui.segmented(&mut *tab).small().w_fill().children(|group| {
                            group.item(0u8, tr("Lua 脚本", "Lua Script"));
                            group.item(1u8, tr("快捷命令", "Quick Commands"));
                        });
                        if *tab == 0 {
                            let script_changed = ui
                                .textarea(&mut templates[index].state.script_source)
                                .mono()
                                .w_fill()
                                .multiline(9)
                                .placeholder(tr("-- Lua 脚本...", "-- Lua script..."))
                                .changed();
                            if script_changed {
                                let state = &mut templates[index].state;
                                state.script_enabled = !state.script_source.trim().is_empty();
                                *dirty = true;
                            }
                        } else {
                            let commands_changed = ui
                                .textarea(edit_commands)
                                .mono()
                                .w_fill()
                                .multiline(9)
                                .placeholder(tr(
                                    "分组/名称=内容（分组可省略），每行一条",
                                    "Group/Name=content (group optional), one per line",
                                ))
                                .changed();
                            if commands_changed {
                                templates[index].commands = parse_edit_commands(edit_commands);
                                *dirty = true;
                            }
                            ui.text(tr(
                                "格式：分组/名称=内容，每行一条",
                                "Format: Group/Name=content, one per line",
                            ))
                            .text_sm()
                            .muted();
                        }
                        ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                            if ui
                                .button(tr("应用", "Apply"))
                                .small()
                                .primary()
                                .clicked()
                            {
                                apply_idx = Some(index);
                            }
                            if ui.button(tr("保存", "Save")).small().clicked() {
                                save_clicked = true;
                            }
                            ui.spacer();
                            let more = ui
                                .button("⋯")
                                .small()
                                .ghost()
                                .tooltip(tr("更多操作", "More actions"))
                                .response();
                            let _ = ui.popover(&more).children(|ui| {
                                if ui
                                    .menu_item(tr("删除模板", "Delete Template"))
                                    .danger()
                                    .clicked()
                                {
                                    delete_idx = Some(index);
                                }
                            });
                        });
                    } else {
                        ui.column()
                            .w_fill()
                            .p(24.0)
                            .items_center()
                            .gap(6.0)
                            .children(|ui| {
                                ui.text(tr(
                                    "暂无模板，点击左侧 + 新建或上方保存当前",
                                    "No templates yet. Click + on the left or Save Current above.",
                                ))
                                .text_sm()
                                .muted();
                            });
                    }
                });
            });
            ui.separator();
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text(tr(
                    "切换或关闭时自动保存",
                    "Auto-saved on switch or close",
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
            // 切换前落盘已修改内容，再加载新模板的快捷命令文本
            if *dirty {
                let _ = save_config_templates(templates);
                *dirty = false;
            }
            *selected = Some(index);
            *edit_commands = format_edit_commands(&templates[index].commands);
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
        templates.push(ConfigTemplate {
            name,
            state: SessionState::default(),
            commands: Vec::new(),
        });
        *selected = Some(index);
        edit_commands.clear();
        let _ = save_config_templates(templates);
        *dirty = false;
    }
    if save_current_clicked {
        let trimmed = save_name.trim();
        let template_name = if trimmed.is_empty() {
            tr("未命名", "Untitled").to_string()
        } else {
            trimmed.to_string()
        };
        let state = session.to_state();
        let existing = templates
            .iter()
            .position(|template| template.name == template_name);
        let index = if let Some(index) = existing {
            let template = &mut templates[index];
            template.state = state;
            template.commands = commands.clone();
            index
        } else {
            templates.push(ConfigTemplate {
                name: template_name,
                state,
                commands: commands.clone(),
            });
            templates.len() - 1
        };
        *selected = Some(index);
        *edit_commands = format_edit_commands(&templates[index].commands);
        save_name.clear();
        let _ = save_config_templates(templates);
        *dirty = false;
        session.toast = Some(tr("模板已保存", "Template saved").to_string());
    }
    if save_clicked {
        let _ = save_config_templates(templates);
        *dirty = false;
        session.toast = Some(tr("模板已保存", "Template saved").to_string());
    }
    if let Some(index) = apply_idx {
        if index < templates.len() {
            let template_name = templates[index].name.clone();
            let template_commands = templates[index].commands.clone();
            session.apply_template(&templates[index].state);
            *commands = template_commands;
            let _ = crate::storage::save_commands(commands);
            if *dirty {
                let _ = save_config_templates(templates);
                *dirty = false;
            }
            session.toast = Some(format!(
                "{} {template_name}",
                tr("已应用模板", "Applied template")
            ));
            ui.close_dialog("config_templates");
        }
    }
    if let Some(index) = delete_idx {
        if index < templates.len() {
            templates.remove(index);
            *dirty = false;
            let _ = save_config_templates(templates);
            if templates.is_empty() {
                *selected = None;
                edit_commands.clear();
            } else {
                let next = index.min(templates.len() - 1);
                *selected = Some(next);
                *edit_commands = format_edit_commands(&templates[next].commands);
            }
        }
    }
    if close_clicked {
        if *dirty {
            let _ = save_config_templates(templates);
            *dirty = false;
        }
        ui.close_dialog("config_templates");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_edit_commands_supports_optional_group() {
        let commands = parse_edit_commands(
            "AT=AT\n调试/设备类型 = AT+GETDEVTYPE: \n/无分组= X \n=空名\n无等号\n",
        );
        assert_eq!(
            commands,
            vec![
                QuickCommand {
                    group: String::new(),
                    name: "AT".to_string(),
                    payload: "AT".to_string(),
                },
                QuickCommand {
                    group: "调试".to_string(),
                    name: "设备类型".to_string(),
                    payload: "AT+GETDEVTYPE:".to_string(),
                },
                QuickCommand {
                    group: String::new(),
                    name: "无分组".to_string(),
                    payload: "X".to_string(),
                },
            ]
        );
    }

    #[test]
    fn edit_commands_roundtrip() {
        let commands = vec![
            QuickCommand {
                group: "调试".to_string(),
                name: "版本".to_string(),
                payload: "AT+GMR".to_string(),
            },
            QuickCommand {
                group: String::new(),
                name: "AT".to_string(),
                payload: "AT".to_string(),
            },
        ];
        let text = format_edit_commands(&commands);
        assert_eq!(text, "调试/版本=AT+GMR\nAT=AT");
        assert_eq!(parse_edit_commands(&text), commands);
    }
}
