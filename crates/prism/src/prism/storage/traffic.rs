//! Cumulative counters are updated under the redb writer lock for their full read-modify-write.

use anyhow::Context;
use redb::{ReadableDatabase, ReadableTable};

use super::{ClientCumulativeStats, OptimizerStatsSnapshot, StorageEngine, TABLE_CUMULATIVE_STATS};
use crate::prism::telemetry::now_unix_ms;

fn scoped_stats(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    scope: &str,
) -> anyhow::Result<ClientCumulativeStats> {
    Ok(table
        .get(scope)?
        .map(|row| serde_json::from_slice(row.value()))
        .transpose()
        .context("invalid cumulative stats")?
        .unwrap_or_default())
}

impl StorageEngine {
    pub fn load_cumulative_stats(&self) -> anyhow::Result<ClientCumulativeStats> {
        self.load_scoped_stats("default")
    }

    pub fn load_scoped_stats(&self, scope: &str) -> anyhow::Result<ClientCumulativeStats> {
        let tx = self.db.begin_read()?;
        scoped_stats(&tx.open_table(TABLE_CUMULATIVE_STATS)?, scope)
    }

    pub fn record_session_stats(
        &self,
        delta: &OptimizerStatsSnapshot,
    ) -> anyhow::Result<ClientCumulativeStats> {
        self.record_scoped_session_stats("default", delta)
    }

    pub fn record_scoped_session_stats(
        &self,
        scope: &str,
        delta: &OptimizerStatsSnapshot,
    ) -> anyhow::Result<ClientCumulativeStats> {
        let tx = self.db.begin_write()?;
        let total = {
            let mut table = tx.open_table(TABLE_CUMULATIVE_STATS)?;
            let mut cur = scoped_stats(&table, scope)?;
            cur.raw_bytes = cur.raw_bytes.saturating_add(delta.raw_bytes);
            cur.wire_bytes = cur.wire_bytes.saturating_add(delta.wire_bytes);
            cur.saved_bytes = cur.saved_bytes.saturating_add(delta.saved_bytes);
            cur.sessions_count = cur.sessions_count.saturating_add(1);
            cur.last_session_at = now_unix_ms();
            cur.saved_ratio = if cur.raw_bytes == 0 {
                0.0
            } else {
                cur.raw_bytes.saturating_sub(cur.wire_bytes) as f64 / cur.raw_bytes as f64
            };

            let bytes = serde_json::to_vec(&cur)?;
            table.insert(scope, bytes.as_slice())?;
            cur
        };
        tx.commit()?;
        Ok(total)
    }

    pub fn reset_cumulative_stats(&self) -> anyhow::Result<()> {
        self.reset_scoped_stats("default")
    }

    pub fn reset_scoped_stats(&self, scope: &str) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        tx.open_table(TABLE_CUMULATIVE_STATS)?.remove(scope)?;
        tx.commit()?;
        Ok(())
    }
}
