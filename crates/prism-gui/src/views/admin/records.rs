use super::*;
use prism_native::prism::tunnel::manager::ServiceSnapshot;

pub(super) fn connections(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    grid(m, ui, |m, ui, grid| {
        search(ui, &mut grid.filter, s.admin_filter_connections);
        let query = grid.filter.trim().to_lowercase();
        let mut rows = m
            .admin
            .connections
            .iter()
            .filter(|v| matches_filter(&query, &[&v.id, &v.client, &v.host, &v.upstream]))
            .collect::<Vec<_>>();
        if rows.is_empty() {
            empty_filter(ui, s, &mut grid.filter, s.admin_no_active_connections);
            return;
        }
        let total = m.admin.connections.len();
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            section(ui, Icon::Link, s.admin_active_connections);
            count(ui, rows.len(), total);
        });
        if let Some(sort) = grid.sort {
            rows.sort_by(|a, b| {
                sort.order(match sort.column {
                    1 => a.upstream.cmp(&b.upstream),
                    2 => b.started_at_unix_ms.cmp(&a.started_at_unix_ms),
                    3 => a.raw_bytes.cmp(&b.raw_bytes),
                    4 => a.wire_bytes.cmp(&b.wire_bytes),
                    _ => a.client.cmp(&b.client),
                })
            });
        }
        let cols = [
            Col::new(s.admin_client_route).sortable(),
            Col::new(s.admin_upstream).sortable(),
            Col::new(s.admin_duration).w(112).sortable(),
            Col::new(s.client_raw).w(95).sortable(),
            Col::new(s.client_wire).w(95).sortable(),
            Col::new(s.common_actions).w(90),
        ];
        let now = now_unix_ms();
        let height = table_height(rows.len(), 58, ui);
        let mut action = None;
        let response = ui
            .table(&cols, rows.len())
            .h(height)
            .row_height(58)
            .sort(&mut grid.sort)
            .show(|row, i| {
                let session = rows[i];
                row.cell(|ui| lines(ui, &session.client, &session.host));
                row.cell(|ui| lines(ui, &session.upstream, &session.id));
                row.text(metrics::duration(
                    now.saturating_sub(session.started_at_unix_ms) / 1000,
                ))
                .text_sm()
                .tooltip(metrics::date(session.started_at_unix_ms, "—"));
                row.text(metrics::bytes(session.raw_bytes)).text_sm();
                row.text(metrics::bytes(session.wire_bytes)).text_sm();
                row.cell(|ui| {
                    ui.key(&session.id, |ui| {
                        ui.row().gap(2).items_center().children(|ui| {
                            if icon_button(ui, Icon::Details, s.admin_session_details) {
                                action = Some(Dialog::Connection(session.clone()));
                            }
                            if !m.admin_busy() && icon_button(ui, Icon::Unlink, s.admin_disconnect)
                            {
                                action = Some(Dialog::Confirm(Confirm::Close(session.id.clone())));
                            }
                        });
                    })
                });
            });
        if let Some(action) = action.or_else(|| {
            response
                .activated()
                .map(|i| Dialog::Connection(rows[i].clone()))
        }) {
            m.show(action);
        }
    });
}

fn search_service(item: &ServiceSnapshot, query: &str) -> bool {
    let v = &item.service;
    matches_filter(
        query,
        &[
            &v.name,
            &item.client_id,
            &item.remote,
            &v.local_addr,
            &v.remote_addr,
            &v.proto,
            &v.masquerade_host,
        ],
    )
}

fn role(ui: &mut Ui<'_>, s: &Strings, primary: bool) {
    if primary {
        ui.badge(s.admin_primary).success();
    } else {
        ui.badge(s.admin_standby);
    }
}

pub(super) fn services(m: &mut Model, ui: &mut Ui<'_>, preview: bool) {
    let s = m.strings();
    // A preview never modifies the full table's filter or sort.
    grid(m, ui, |m, ui, grid| {
        if !preview {
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                search(ui, &mut grid.filter, s.admin_services_filter);
                ui.switch(&mut m.admin.primary_only, s.admin_primary_only);
            });
        }
        let query = grid.filter.trim().to_lowercase();
        let mut rows = m
            .admin
            .services
            .iter()
            .filter(|v| {
                preview || ((!m.admin.primary_only || v.primary) && search_service(v, &query))
            })
            .collect::<Vec<_>>();
        if preview {
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                section(ui, Icon::Containers, s.admin_service_preview);
                count(ui, rows.len().min(6), rows.len());
            });
        } else {
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                section(ui, Icon::Containers, s.admin_published);
                count(ui, rows.len(), m.admin.services.len());
            });
        }
        if rows.is_empty() {
            if !preview && m.admin.primary_only && !m.admin.services.is_empty() {
                empty(ui, Icon::Search, s.common_no_match, "");
                if ui
                    .button(s.common_clear_search)
                    .ghost()
                    .icon(Icon::Close)
                    .clicked()
                {
                    m.admin.primary_only = false;
                    grid.filter.clear();
                }
            } else {
                empty_filter(ui, s, &mut grid.filter, s.admin_no_services_found);
            }
            return;
        }
        if let Some(sort) = grid.sort {
            rows.sort_by(|a, b| {
                sort.order(match sort.column {
                    1 => a.client_id.cmp(&b.client_id),
                    2 => a.service.local_addr.cmp(&b.service.local_addr),
                    3 => a.service.proto.cmp(&b.service.proto),
                    4 => a.primary.cmp(&b.primary),
                    _ => a.service.name.cmp(&b.service.name),
                })
            });
        }
        if preview {
            rows.truncate(6);
        }
        let columns = [
            Col::new(s.admin_col_service_name).sortable(),
            Col::new(s.admin_col_client_id).sortable(),
            Col::new(s.admin_routing).sortable(),
            Col::new(s.admin_col_protocol).sortable().w(103),
            Col::new(s.admin_col_role).sortable().w(108),
            Col::new("").w(54),
        ];
        let mut action = None;
        let height = table_height(rows.len(), 56, ui);
        let response = ui
            .table(&columns, rows.len())
            .h(height)
            .row_height(56)
            .sort(&mut grid.sort)
            .show(|row, i| {
                let item = rows[i];
                let service = &item.service;
                row.cell(|ui| lines(ui, &service.name, &service.masquerade_host));
                row.cell(|ui| {
                    lines(
                        ui,
                        if item.client_id.trim().is_empty() {
                            s.admin_unattached
                        } else {
                            &item.client_id
                        },
                        &item.remote,
                    )
                });
                row.cell(|ui| {
                    lines(
                        ui,
                        if service.route_only {
                            s.admin_route_only
                        } else {
                            &service.local_addr
                        },
                        &service.remote_addr,
                    )
                });
                row.text(service.proto.to_ascii_uppercase()).text_sm();
                row.cell(|ui| role(ui, s, item.primary));
                row.cell(|ui| {
                    if icon_button(ui, Icon::ChevronRight, s.admin_service_details) {
                        action = Some(i);
                    }
                });
            });
        if let Some(i) = action.or_else(|| response.activated()) {
            m.show(Dialog::Service(rows[i].clone()));
        }
    });
}

struct Connector<'a> {
    client: &'a str,
    remote: &'a str,
    services: Vec<&'a ServiceSnapshot>,
    primary: usize,
    names: String,
}

fn grouped(items: &[ServiceSnapshot]) -> (Vec<Connector<'_>>, Vec<&ServiceSnapshot>) {
    let mut groups = std::collections::BTreeMap::new();
    let mut unattached = vec![];
    for item in items {
        if item.client_id.trim().is_empty() {
            unattached.push(item);
            continue;
        }
        let connector = groups
            .entry(item.client_id.as_str())
            .or_insert_with(|| Connector {
                client: &item.client_id,
                remote: &item.remote,
                services: vec![],
                primary: 0,
                names: String::new(),
            });
        connector.services.push(item);
        connector.primary += usize::from(item.primary);
    }
    let groups = groups
        .into_values()
        .map(|mut c| {
            c.services.sort_by_key(|v| &v.service.name);
            c.names = c
                .services
                .iter()
                .map(|v| format!("{} ({})", v.service.name, v.service.proto.to_uppercase()))
                .collect::<Vec<_>>()
                .join(", ");
            c
        })
        .collect();
    (groups, unattached)
}

fn published_count(s: &Strings, count: usize) -> String {
    if count == 1 {
        s.admin_connector_services_one
    } else {
        s.admin_connector_services
    }
    .replace("{count}", &count.to_string())
}

pub(super) fn connectors(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    grid(m, ui, |m, ui, grid| {
        search(ui, &mut grid.filter, s.admin_connectors_filter);
        let query = grid.filter.trim().to_lowercase();
        let (mut rows, mut unattached) = grouped(&m.admin.services);
        rows.retain(|c| c.services.iter().any(|v| search_service(v, &query)));
        unattached.retain(|v| search_service(v, &query));
        if rows.is_empty() && unattached.is_empty() {
            empty_filter(ui, s, &mut grid.filter, s.admin_connectors_empty);
            return;
        }
        if !rows.is_empty() {
            let published = rows.iter().map(|c| c.services.len()).sum::<usize>();
            let count = if rows.len() == 1 {
                s.admin_connector_count_one
            } else {
                s.admin_connector_count
            }
            .replace("{count}", &rows.len().to_string());
            section(
                ui,
                Icon::Diagram,
                &format!("{count} · {}", published_count(s, published)),
            );
            if let Some(sort) = grid.sort {
                rows.sort_by(|a, b| {
                    sort.order(match sort.column {
                        1 => a.remote.cmp(b.remote),
                        2 => a.primary.cmp(&b.primary),
                        3 => a.services.len().cmp(&b.services.len()),
                        _ => a.client.cmp(b.client),
                    })
                });
            }
            let cols = [
                Col::new(s.admin_col_client_id).sortable(),
                Col::new(s.admin_col_remote_addr).sortable(),
                Col::new(s.admin_col_role).w(105).sortable(),
                Col::new(s.admin_col_published_services).sortable(),
                Col::new("").w(54),
            ];
            let height = table_height(rows.len(), 58, ui);
            let mut open = None;
            let response = ui
                .table(&cols, rows.len())
                .row_height(58)
                .h(height)
                .sort(&mut grid.sort)
                .show(|row, i| {
                    let c = &rows[i];
                    row.text(c.client).font_medium().tooltip(c.client);
                    row.text(c.remote).tooltip(c.remote);
                    row.cell(|ui| {
                        if c.primary != 0 && c.primary != c.services.len() {
                            ui.badge(s.admin_connector_mixed).primary();
                        } else {
                            role(ui, s, c.primary != 0);
                        }
                    });
                    row.cell(|ui| lines(ui, &published_count(s, c.services.len()), &c.names));
                    row.cell(|ui| {
                        if icon_button(ui, Icon::ArrowUpRight, s.admin_view_services) {
                            open = Some(i);
                        }
                    });
                });
            if let Some(i) = open.or_else(|| response.activated()) {
                let id = rows[i].client.to_owned();
                m.admin.grid(Page::Services).filter = id;
                m.admin.primary_only = false;
                m.navigate(Page::Services);
                return;
            }
        }
        if !unattached.is_empty() {
            section(ui, Icon::Containers, s.admin_connectors_unattached);
            let mut selected = None;
            for item in unattached {
                setting(ui, &item.service.name, &item.service.remote_addr, |ui| {
                    if icon_button(ui, Icon::Details, s.admin_service_details) {
                        selected = Some(item.clone());
                    }
                });
            }
            if let Some(item) = selected {
                m.show(Dialog::Service(item));
            }
        }
    });
}

pub(super) fn per_service(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    grid(m, ui, |m, ui, grid| {
        ui.row().w_fill().gap(12).items_center().children(|ui| {
            section(ui, Icon::Containers, s.admin_per_service);
            search(ui, &mut grid.filter, s.common_filter);
        });
        let query = grid.filter.trim().to_lowercase();
        let mut rows = m
            .admin
            .by_service
            .iter()
            .filter(|(name, _)| matches_filter(&query, &[name]))
            .map(|(name, v)| (name, Bytes::session(v)))
            .collect::<Vec<_>>();
        if rows.is_empty() {
            empty_filter(ui, s, &mut grid.filter, s.common_no_data);
            return;
        }
        rows.sort_by(|a, b| match grid.sort {
            Some(sort) => sort.order(match sort.column {
                1 => a.1.raw.cmp(&b.1.raw),
                2 => a.1.wire.cmp(&b.1.wire),
                3 => a.1.ratio().total_cmp(&b.1.ratio()),
                _ => a.0.cmp(b.0),
            }),
            None => a.0.cmp(b.0),
        });
        let cols = [
            Col::new(s.admin_col_service_name).sortable(),
            Col::new(s.client_raw).sortable(),
            Col::new(s.client_wire).sortable(),
            Col::new(s.traffic_ratio).sortable(),
        ];
        let height = table_height(rows.len(), 44, ui).min(223.0);
        ui.table(&cols, rows.len())
            .row_height(44)
            .h(height)
            .sort(&mut grid.sort)
            .show(|row, i| {
                let (name, v) = rows[i];
                row.text(name).font_medium().tooltip(name);
                row.text(metrics::bytes(v.raw));
                row.text(metrics::bytes(v.wire));
                row.text(metrics::pct(v.ratio()));
            });
    });
}
