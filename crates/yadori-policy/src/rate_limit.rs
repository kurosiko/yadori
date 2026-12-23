use std::collections::{BTreeMap, VecDeque};

use crate::{Reason, Timestamp};

pub const DEFAULT_RATE_LIMIT_MAX: usize = 30;
pub const DEFAULT_RATE_LIMIT_WINDOW_SECS: i64 = 60;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct RateKey {
    client_id: String,
    plugin_id: String,
    tool: String,
}

/// Pure sliding-window rate limiter keyed by `(client_id, plugin_id, tool)`.
#[derive(Debug, Clone)]
pub struct RateLimiter {
    max_requests: usize,
    window_secs: i64,
    hits: BTreeMap<RateKey, VecDeque<Timestamp>>,
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new(DEFAULT_RATE_LIMIT_MAX, DEFAULT_RATE_LIMIT_WINDOW_SECS)
    }
}

impl RateLimiter {
    pub fn new(max_requests: usize, window_secs: i64) -> Self {
        assert!(window_secs > 0, "rate limit window_secs must be positive");
        Self {
            max_requests,
            window_secs,
            hits: BTreeMap::new(),
        }
    }

    pub fn check_and_record(
        &mut self,
        client_id: &str,
        plugin_id: &str,
        tool: &str,
        now: Timestamp,
    ) -> Result<(), Reason> {
        let key = RateKey {
            client_id: client_id.to_string(),
            plugin_id: plugin_id.to_string(),
            tool: tool.to_string(),
        };
        let queue = self.hits.entry(key).or_default();
        let cutoff = now.saturating_sub(self.window_secs);
        while let Some(&oldest) = queue.front() {
            if oldest <= cutoff {
                queue.pop_front();
            } else {
                break;
            }
        }
        // Discard future timestamps only if the clock jumped backwards beyond window.
        if queue.len() >= self.max_requests {
            return Err(Reason::RateLimited);
        }
        queue.push_back(now);
        Ok(())
    }

    pub fn remaining(&self, client_id: &str, plugin_id: &str, tool: &str, now: Timestamp) -> usize {
        let key = RateKey {
            client_id: client_id.to_string(),
            plugin_id: plugin_id.to_string(),
            tool: tool.to_string(),
        };
        let Some(queue) = self.hits.get(&key) else {
            return self.max_requests;
        };
        let cutoff = now.saturating_sub(self.window_secs);
        let active = queue.iter().filter(|&&ts| ts > cutoff).count();
        self.max_requests.saturating_sub(active)
    }
}
