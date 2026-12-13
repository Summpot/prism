use super::*;
use crate::model::dialog::{NewToken, UserEdit};
use prism_native::prism::auth::{TokenType, UserRole};

pub(super) fn accounts(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    let owner = m
        .account
        .access
        .session
        .user_id
        .as_ref()
        .and_then(|id| m.admin.users.iter().find(|user| &user.id == id))
        .or_else(|| m.admin.users.first())
        .map(|user| user.id.clone());
    ui.row().w_fill().items_center().gap(12).children(|ui| {
        ui.segmented(&mut m.admin.tokens_tab)
            .aria_label(s.nav_users)
            .children(|group| {
                group.item(
                    false,
                    s.users_tab_users
                        .replace("{count}", &m.admin.users.len().to_string()),
                );
                group.item(
                    true,
                    s.users_tab_tokens
                        .replace("{count}", &m.admin.tokens.len().to_string()),
                );
            });
        ui.spacer();
        if ui
            .button(s.users_generate_token)
            .primary()
            .icon(Icon::Key)
            .disabled(m.admin_busy() || owner.is_none())
            .when(owner.is_none(), |b| b.tooltip(s.admin_empty_owner))
            .clicked()
            && let Some(owner) = owner
        {
            m.show(Dialog::Create(NewToken::new(owner)));
        }
    });
    ui.key(m.admin.tokens_tab, |ui| {
        if m.admin.tokens_tab {
            grid(m, ui, tokens);
        } else {
            grid(m, ui, users);
        }
    });
}

fn users(m: &mut Model, ui: &mut Ui<'_>, grid: &mut Grid) {
    let s = m.strings();
    if m.admin.users.is_empty() {
        empty(
            ui,
            Icon::Users,
            s.users_no_users_title,
            s.users_no_users_hint,
        );
        return;
    }
    search(ui, &mut grid.filter, s.users_search_users);
    let query = grid.filter.trim().to_lowercase();
    let mut rows = m
        .admin
        .users
        .iter()
        .filter(|v| {
            matches_filter(
                &query,
                &[&v.id, &v.username, v.display_name.as_deref().unwrap_or("")],
            ) || v
                .service_rules
                .iter()
                .any(|r| r.to_lowercase().contains(&query))
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        empty_filter(ui, s, &mut grid.filter, s.users_no_users_title);
        return;
    }
    if let Some(sort) = grid.sort {
        rows.sort_by(|a, b| {
            sort.order(match sort.column {
                1 => (a.role as u8).cmp(&(b.role as u8)),
                2 => a.service_rules.cmp(&b.service_rules),
                3 => a.created_at_unix_ms.cmp(&b.created_at_unix_ms),
                _ => a.username.to_lowercase().cmp(&b.username.to_lowercase()),
            })
        });
    }
    let cols = [
        Col::new(s.admin_col_username).sortable(),
        Col::new(s.users_role).w(118).sortable(),
        Col::new(s.users_rules_label).sortable(),
        Col::new(s.admin_created_login).sortable().w(178),
        Col::new(s.common_actions).w(91),
    ];
    let height = table_height(rows.len(), 62, ui);
    let mut action = None;
    let response = ui
        .table(&cols, rows.len())
        .h(height)
        .row_height(62)
        .sort(&mut grid.sort)
        .show(|row, i| {
            let user = rows[i];
            row.cell(|ui| {
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.avatar(&user.username).size(30);
                    lines(ui, &user.username, &user.id);
                });
            });
            row.cell(|ui| match user.role {
                UserRole::Admin => {
                    ui.badge(s.users_session_admin)
                        .primary()
                        .icon(Icon::ShieldCheck);
                }
                UserRole::Member => {
                    ui.badge(s.client_member);
                }
                UserRole::Disabled => {
                    ui.badge(s.admin_disabled).warning();
                }
            });
            let rules = if user.service_rules.is_empty() {
                if user.role == UserRole::Admin {
                    "—".into()
                } else {
                    s.users_no_rules.into()
                }
            } else {
                user.service_rules.join(", ")
            };
            row.text(&rules).text_sm().tooltip(&rules);
            row.cell(|ui| {
                lines(
                    ui,
                    &metrics::date(user.created_at_unix_ms, "—"),
                    &metrics::date(user.last_login_unix_ms, s.users_never_login),
                )
            });
            row.cell(|ui| {
                ui.key(&user.id, |ui| {
                    ui.row().gap(2).items_center().children(|ui| {
                        if icon_button(ui, Icon::Edit, s.admin_users_edit_title) {
                            action = Some(Dialog::Edit(UserEdit::new(user.clone())));
                        }
                        let (icon, title) = if user.role == UserRole::Admin {
                            (Icon::UserMinus, s.admin_role_demote)
                        } else {
                            (Icon::Shield, s.admin_role_promote)
                        };
                        if user.role != UserRole::Disabled && icon_button(ui, icon, title) {
                            action = Some(Dialog::Confirm(Confirm::Role(user.clone())));
                        }
                    });
                })
            });
        });
    if !m.admin_busy()
        && let Some(dialog) = action.or_else(|| {
            response
                .activated()
                .map(|i| Dialog::Edit(UserEdit::new(rows[i].clone())))
        })
    {
        m.show(dialog);
    }
}

fn token_type(s: &Strings, kind: TokenType) -> &'static str {
    match kind {
        TokenType::Admin => s.users_token_type_admin,
        TokenType::Client => s.users_token_type_client,
        TokenType::Connector => s.users_token_type_connector,
    }
}

fn tokens(m: &mut Model, ui: &mut Ui<'_>, grid: &mut Grid) {
    let s = m.strings();
    if m.admin.tokens.is_empty() {
        empty(
            ui,
            Icon::Key,
            s.users_no_tokens_title,
            if m.admin.users.is_empty() {
                s.admin_empty_owner
            } else {
                s.users_no_tokens_hint
            },
        );
        return;
    }
    search(ui, &mut grid.filter, s.users_search_tokens);
    let query = grid.filter.trim().to_lowercase();
    let mut rows = m
        .admin
        .tokens
        .iter()
        .filter(|v| {
            matches_filter(
                &query,
                &[
                    &v.name,
                    &v.id,
                    &v.user_id,
                    m.admin.owner(&v.user_id),
                    token_type(s, v.token_type),
                ],
            )
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        empty_filter(ui, s, &mut grid.filter, s.users_no_tokens_title);
        return;
    }
    if let Some(sort) = grid.sort {
        rows.sort_by(|a, b| {
            sort.order(match sort.column {
                1 => m.admin.owner(&a.user_id).cmp(m.admin.owner(&b.user_id)),
                2 => a.created_at_unix_ms.cmp(&b.created_at_unix_ms),
                3 => a
                    .expires_at_unix_ms
                    .unwrap_or(u64::MAX)
                    .cmp(&b.expires_at_unix_ms.unwrap_or(u64::MAX)),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            })
        });
    }
    let cols = [
        Col::new(s.admin_col_token_name).sortable(),
        Col::new(s.admin_owner_type).sortable(),
        Col::new(s.admin_created_used).sortable().w(169),
        Col::new(s.admin_col_expires).sortable().w(155),
        Col::new(s.common_actions).w(92),
    ];
    let now = now_unix_ms();
    let height = table_height(rows.len(), 60, ui);
    let mut action = None;
    ui.table(&cols, rows.len())
        .h(height)
        .row_height(60)
        .sort(&mut grid.sort)
        .show(|row, i| {
            let token = rows[i];
            row.cell(|ui| lines(ui, &token.name, &token.id));
            row.cell(|ui| {
                lines(
                    ui,
                    m.admin.owner(&token.user_id),
                    token_type(s, token.token_type),
                )
            });
            row.cell(|ui| {
                lines(
                    ui,
                    &metrics::date(token.created_at_unix_ms, "—"),
                    &metrics::date(token.last_used_unix_ms, s.users_never_used),
                )
            });
            row.cell(|ui| {
                if let Some(expire) = token.expires_at_unix_ms {
                    lines(
                        ui,
                        &metrics::date(expire, "—"),
                        if expire <= now { s.admin_expired } else { "" },
                    );
                } else {
                    ui.text(s.users_never).muted();
                }
            });
            row.cell(|ui| {
                ui.key(&token.id, |ui| {
                    if ui
                        .button(s.users_revoke)
                        .small()
                        .outline()
                        .disabled(m.admin_busy())
                        .clicked()
                    {
                        action = Some(Dialog::Confirm(Confirm::Revoke(
                            token.id.clone(),
                            token.name.clone(),
                        )));
                    }
                })
            });
        });
    if let Some(action) = action {
        m.show(action);
    }
}
