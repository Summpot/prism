use prism_native::prism::{
    storage::ClientCumulativeStats,
    tunnel::{client::loopback_ip_for_service_index, optimizer::OptimizerStatsSnapshot},
};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use time::{OffsetDateTime, UtcOffset};

#[derive(Clone, Copy, Default)]
pub struct Bytes {
    pub raw: u64,
    pub wire: u64,
}

impl Bytes {
    pub fn session(stats: &OptimizerStatsSnapshot) -> Self {
        Self {
            raw: stats.raw_bytes,
            wire: stats.wire_bytes,
        }
    }
    pub fn with_history(self, totals: &ClientCumulativeStats) -> Self {
        Self {
            raw: self.raw.saturating_add(totals.raw_bytes),
            wire: self.wire.saturating_add(totals.wire_bytes),
        }
    }
    pub fn saved(self) -> u64 {
        self.raw.saturating_sub(self.wire)
    }
    pub fn ratio(self) -> f64 {
        self.saved() as f64 / self.raw.max(1) as f64
    }
    pub fn summary(self) -> String {
        format!("{} → {}", bytes(self.raw), bytes(self.wire))
    }
}

#[derive(Clone, Copy, Default)]
pub struct Rate {
    pub up: u64,
    pub down: u64,
    pub total: u64,
}

#[derive(Clone, Copy)]
pub struct Reading {
    at: Instant,
    pub rate: Rate,
}

#[derive(Default)]
pub struct History {
    pub points: VecDeque<Reading>,
    last: Option<(Instant, Rate)>,
}

impl History {
    pub fn latest(&self) -> Rate {
        self.points.back().map(|p| p.rate).unwrap_or_default()
    }

    pub fn age(&self, index: usize) -> f32 {
        self.points.back().map_or(0., |p| {
            p.at.saturating_duration_since(self.points[index].at)
                .as_secs_f32()
        })
    }

    pub fn sample(&mut self, at: Instant, stats: &OptimizerStatsSnapshot) {
        self.record(at, stats, Duration::from_millis(2500));
    }

    pub fn record(&mut self, at: Instant, stats: &OptimizerStatsSnapshot, max_gap: Duration) {
        let current = Rate {
            up: stats.uplink.wire_bytes,
            down: stats.downlink.wire_bytes,
            total: stats.wire_bytes,
        };
        if let Some((last, prev)) = self.last {
            let elapsed = at.saturating_duration_since(last);
            if elapsed < Duration::from_millis(750) {
                return;
            }
            if elapsed > max_gap || current.total < prev.total {
                // Do not draw a line over a period when sampling was suspended.
                self.points.clear();
            } else {
                let rate = |x: u64, y: u64| {
                    (x.saturating_sub(y) as f64 / elapsed.as_secs_f64()).round() as u64
                };
                self.points.push_back(Reading {
                    at,
                    rate: Rate {
                        total: rate(current.total, prev.total),
                        up: rate(current.up, prev.up),
                        down: rate(current.down, prev.down),
                    },
                });
                while self.age(0) > 60.0 {
                    self.points.pop_front();
                }
            }
        }
        self.last = Some((at, current));
    }
}

pub fn bytes(n: u64) -> String {
    let mut size = n as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"] {
        if size < 1024.0 {
            return if unit == "B" || size >= 100.0 {
                format!("{size:.0} {unit}")
            } else {
                format!("{size:.1} {unit}")
            };
        }
        size /= 1024.0;
    }
    format!("{n} B")
}

pub fn rate(n: u64) -> String {
    format!("{}/s", bytes(n))
}
pub fn pct(ratio: f64) -> String {
    format!("{:.1}%", ratio.clamp(0.0, 1.0) * 100.0)
}
pub fn duration(secs: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3600,
        (secs / 60) % 60,
        secs % 60
    )
}
pub fn micros(n: u64) -> String {
    if n >= 1000 {
        format!("{:.2} ms", n as f64 / 1000.0)
    } else {
        format!("{n} µs")
    }
}
pub fn date(ms: u64, never: &str) -> String {
    if ms == 0 {
        return never.into();
    }
    let Ok(t) = OffsetDateTime::from_unix_timestamp((ms / 1000) as i64) else {
        return never.into();
    };
    let t = t.to_offset(UtcOffset::local_offset_at(t).unwrap_or(UtcOffset::UTC));
    format!(
        "{}-{:02}-{:02} {:02}:{:02}",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute()
    )
}

pub fn virtual_address(index: usize, listen: &str) -> Option<String> {
    let ip = loopback_ip_for_service_index(index)?;
    let port = listen
        .rsplit(':')
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(25565);
    Some(if port == 25565 {
        ip.to_string()
    } else {
        format!("{ip}:{port}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_use_elapsed_time_and_saturate() {
        let t = Instant::now();
        let mut h = History::default();
        let mut s = OptimizerStatsSnapshot::default();
        h.sample(t, &s);
        s.wire_bytes = 256;
        h.sample(t + Duration::from_secs(2), &s);
        assert_eq!(h.latest().total, 128);
        s.wire_bytes = 1;
        h.sample(t + Duration::from_secs(3), &s);
        assert_eq!(h.latest().total, 0);
        h.sample(t + Duration::from_secs(30), &s);
        assert!(h.points.is_empty());
        assert_eq!(Bytes { raw: 2, wire: 8 }.ratio(), 0.0);
        assert_eq!(
            Bytes {
                raw: 1000,
                wire: 800
            }
            .with_history(&ClientCumulativeStats {
                raw_bytes: 1000,
                wire_bytes: 200,
                ..Default::default()
            })
            .ratio(),
            0.5
        );
    }
    #[test]
    fn server_history_handles_variable_intervals_and_suspension() {
        let mut history = History::default();
        let now = Instant::now();
        let gap = Duration::from_secs(7);
        for i in [0u64, 3, 7, 10] {
            let value = OptimizerStatsSnapshot {
                wire_bytes: i * 512,
                ..Default::default()
            };
            history.record(now + Duration::from_secs(i), &value, gap);
        }
        assert_eq!(history.latest().total, 512);
        assert_eq!(history.age(0), 7.);
        assert_eq!(history.age(1), 3.);
        let value = OptimizerStatsSnapshot {
            wire_bytes: 9999,
            ..Default::default()
        };
        history.record(now + Duration::from_secs(30), &value, gap);
        assert!(history.points.is_empty());
    }

    #[test]
    fn aliases_and_port_follow_the_actual_listener() {
        assert_eq!(virtual_address(0, "127.0.0.1:25565").unwrap(), "127.0.0.1");
        assert_eq!(
            virtual_address(1, "[::1]:25566").unwrap(),
            "127.0.0.2:25566"
        );
    }
}
