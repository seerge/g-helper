//! Hardware trace format and replay primitives.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TraceHeader {
    pub schema_version: u32,
    pub model: String,
    pub bios: String,
    pub upstream_revision: String,
    pub source: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TraceEvent {
    pub elapsed_ms: u64,
    pub operation: String,
    pub device_id: Option<u32>,
    pub input: Vec<u8>,
    pub output: Vec<u8>,
    pub result: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TraceFile {
    pub header: TraceHeader,
    pub events: Vec<TraceEvent>,
}

#[derive(Debug, Error)]
pub enum TraceError {
    #[error("invalid trace JSON: {0}")]
    InvalidJson(#[from] serde_json::Error),
}

impl TraceFile {
    pub fn new(header: TraceHeader) -> Self {
        Self {
            header,
            events: Vec::new(),
        }
    }

    pub fn push(&mut self, event: TraceEvent) {
        self.events.push(event);
    }

    pub fn to_json(&self) -> Result<String, TraceError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn from_json(input: &str) -> Result<Self, TraceError> {
        Ok(serde_json::from_str(input)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_round_trips() {
        let mut trace = TraceFile::new(TraceHeader {
            schema_version: 1,
            model: String::from("fixture"),
            bios: String::from("test"),
            upstream_revision: String::from("unknown"),
            source: String::from("unit-test"),
        });
        trace.push(TraceEvent {
            elapsed_ms: 12,
            operation: String::from("DSTS"),
            device_id: Some(0x0012_0057),
            input: vec![1, 2],
            output: vec![3, 4],
            result: String::from("ok"),
        });

        let decoded =
            TraceFile::from_json(&trace.to_json().expect("serialize")).expect("deserialize");
        assert_eq!(decoded.events.len(), 1);
        assert_eq!(decoded.events[0].device_id, Some(0x0012_0057));
    }
}
