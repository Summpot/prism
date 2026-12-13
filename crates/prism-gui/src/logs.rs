use prism_native::prism::logging::LogEntry;

pub struct Logbook {
    pub entries: Vec<LogEntry>,
    pub filter: String,
    pub level: usize,
    pub wrap: bool,
    pub follow: bool,
    pub jump: bool,
    pub paused: bool,
    pub changed: bool,
}

impl Default for Logbook {
    fn default() -> Self {
        Self {
            entries: vec![],
            filter: String::new(),
            level: 0,
            wrap: true,
            follow: true,
            paused: false,
            jump: true,
            changed: false,
        }
    }
}

pub const LEVELS: [&str; 6] = ["", "INFO", "WARN", "ERROR", "DEBUG", "TRACE"];

impl Logbook {
    pub fn matching(&self) -> Vec<&LogEntry> {
        let needle = self.filter.trim().to_lowercase();
        self.entries
            .iter()
            .filter(|e| {
                (self.level == 0 || e.level.eq_ignore_ascii_case(LEVELS[self.level]))
                    && (needle.is_empty()
                        || [&e.level, &e.target, &e.message, &e.timestamp]
                            .iter()
                            .any(|f| f.to_lowercase().contains(&needle)))
            })
            .collect()
    }

    pub fn text(&self) -> String {
        self.matching()
            .into_iter()
            .map(line)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn line(e: &LogEntry) -> String {
    format!(
        "[{}] [{}] {}: {}",
        e.timestamp, e.level, e.target, e.message
    )
}

pub fn source(target: &str) -> &str {
    target
        .rmatch_indices("::")
        .nth(1)
        .map_or(target, |(i, _)| &target[i + 2..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_and_export_share_the_same_rows() {
        let mut log = Logbook::default();
        for level in ["WARN", "INFO"] {
            log.entries.push(LogEntry {
                level: level.into(),
                target: "prism::tunnel::client".into(),
                message: "Retrying 服务器".into(),
                timestamp: "11:22:33".into(),
            });
        }
        log.level = 2;
        for query in ["RETRY", "服务器", "TUnnel::client", "warn"] {
            log.filter = query.into();
            assert_eq!(
                log.text(),
                "[11:22:33] [WARN] prism::tunnel::client: Retrying 服务器"
            );
        }
        assert_eq!(source(&log.entries[0].target), "tunnel::client");
        log.filter = "debug".into();
        assert!(log.matching().is_empty());
    }
}
