//! Shared CPU renderer and session fixtures for the page tests.
mod admin;
mod client;
mod monitoring;
mod settings;

use cpui::{App, Bitmap, Ui};
use cpui_test::{Harness, Setup};

use super::show;
use crate::{
    desktop::icon,
    i18n::Language,
    links::parse_profile,
    model::Model,
    preferences::{Mode, Preferences},
    profiles::Profiles,
};

struct TestApp {
    m: Model,
    logo: Bitmap,
}
impl App for TestApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        show(&mut self.m, ui, &self.logo);
    }
}

fn setup(lang: Language, dark: bool, w: i32, h: i32) -> Harness<TestApp> {
    let prefs = Preferences {
        locale: lang,
        theme: if dark { Mode::Dark } else { Mode::Light },
        ..Default::default()
    };
    let (light, night) = prefs.themes();
    let mut m = Model::new(prefs, Profiles::default(), Default::default(), false);
    m.visible = true;
    m.has_tray = true;
    let mut fonts = cpui_test::fonts();
    if lang == Language::Chinese {
        fonts.ui.push(cpui::FontSpec::Name(
            if cfg!(windows) {
                "Microsoft YaHei"
            } else if cfg!(target_os = "macos") {
                "PingFang SC"
            } else {
                "Noto Sans CJK SC"
            }
            .into(),
        ));
    }
    Harness::with(
        Setup::new()
            .size(w, h)
            .fonts(fonts)
            .theme(if dark { night } else { light }),
        TestApp { m, logo: icon() },
    )
}

/// Pass PRISM_RENDER_DIR to save the exact CPU framebuffer for visual review.
fn capture(h: &Harness<TestApp>, name: &str) {
    let image = h.snapshot();
    assert!(image.pixels.iter().any(|&v| v != image.pixels[0]));
    if let Some(dir) = std::env::var_os("PRISM_RENDER_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pixels = image
            .pixels
            .iter()
            .flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
            .collect::<Vec<_>>();
        std::fs::write(
            dir.join(format!("{name}.png")),
            cpui_render::png::encode(image.width, image.height, &pixels),
        )
        .unwrap();
    }
}

fn profiles(m: &mut Model) {
    for addr in [
        "quic://relay.example.org:7000?name=Tokyo",
        "tcp://play.example.com?name=Studio",
        "wss://home.example.net?name=Home",
    ] {
        m.profiles
            .upsert(parse_profile(addr).unwrap(), false)
            .unwrap();
    }
}

fn connected(m: &mut Model) {
    use prism_native::prism::tunnel::{
        optimizer::{DirectionStatsSnapshot, Quantiles},
        protocol::RegisteredService,
    };
    use std::time::{Duration, Instant};
    profiles(m);
    m.connect();
    m.status.state = "connected".into();
    m.status.actual_transport = Some("quic".into());
    m.since = Some(Instant::now() - Duration::from_secs(864));
    m.account.ready = true;
    m.account.access.github = true;
    let session = &mut m.account.access.session;
    session.authenticated = true;
    session.username = Some("Mira".into());
    session.user_id = Some("u-01".into());
    session.is_admin = true;
    for (i, name) in ["workshop", "survival", "family"].into_iter().enumerate() {
        m.status.known_services.push(RegisteredService {
            name: name.into(),
            proto: "tcp".into(),
            local_addr: format!("10.0.0.{i}:25565"),
            remote_addr: format!("{name}.example.net"),
            middleware: Some("minecraft".into()),
            ..Default::default()
        });
    }
    let data = &mut m.status.stats;
    let lat = Quantiles {
        p50_us: 90,
        p90_us: 153,
        p99_us: 701,
        max_us: 1345,
    };
    data.uplink = DirectionStatsSnapshot {
        batches: 109,
        batching_delay: lat,
        compression_time: lat,
        ..Default::default()
    };
    data.downlink = DirectionStatsSnapshot {
        batches: 345,
        batching_delay: lat,
        compression_time: lat,
        ..Default::default()
    };
    data.link_rate_bps = 82_000_000.;
    data.link_rate_measured = true;
    data.urgent_batches = 152;
    data.timer_batches = 40;
    data.threshold_batches = 205;
    data.explicit_batches = 4;
    let t = Instant::now() - Duration::from_secs(60);
    for i in 0..=60 {
        let phase = i as f64;
        data.uplink.wire_bytes += (50_000.0 + 43_000.0 * (phase / 2.8).sin()) as u64;
        data.downlink.wire_bytes +=
            (230_000.0 + 134_000.0 * (phase / 3.1).cos() + 60_000. * (phase / 1.1).sin()) as u64;
        data.wire_bytes = data.uplink.wire_bytes + data.downlink.wire_bytes;
        m.history.sample(t + Duration::from_secs(i), data);
        if i % 3 == 0 {
            m.admin
                .history
                .record(t + Duration::from_secs(i), data, Duration::from_secs(7));
        }
    }
    data.uplink.raw_bytes = data.uplink.wire_bytes * 3;
    data.downlink.raw_bytes = data.downlink.wire_bytes * 4;
    data.raw_bytes = data.uplink.raw_bytes + data.downlink.raw_bytes;
    data.saved_bytes = data.raw_bytes - data.wire_bytes;
    m.totals.raw_bytes = 384_000_000;
    m.totals.wire_bytes = 207_000_000;
    m.totals.sessions_count = 20;
    m.totals.last_session_at = 1_810_458_220_222;
}
