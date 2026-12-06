use serde::Serialize;
use std::{collections::VecDeque, sync::Mutex};

const CAPACITY: usize = 500;

#[derive(Clone, Serialize)]
pub struct OutputLine {
    pub sequence: u64,
    pub source: String,
    pub text: String,
}

#[derive(Default)]
pub struct OutputLog(Mutex<VecDeque<OutputLine>>);

impl OutputLog {
    pub fn push(&self, source: &str, text: &str) {
        // Signed media URLs can appear in errors. Keep the rest of the diagnostic.
        let text: String = text
            .split_inclusive(char::is_whitespace)
            .map(|part| {
                if part.contains("://") && (part.contains('?') || part.contains("/videoplayback/"))
                {
                    if part.ends_with(char::is_whitespace) {
                        "[media URL] "
                    } else {
                        "[media URL]"
                    }
                } else {
                    part
                }
            })
            .flat_map(str::chars)
            .filter(|c| !c.is_control() || *c == '\t')
            .take(2048)
            .collect();
        if text.trim().is_empty() {
            return;
        }
        let mut lines = self.0.lock().unwrap();
        let sequence = lines.back().map_or(1, |line| line.sequence + 1);
        if lines.len() == CAPACITY {
            lines.pop_front();
        }
        lines.push_back(OutputLine {
            sequence,
            source: source.to_owned(),
            text,
        });
    }
    pub fn since(&self, after: u64) -> Vec<OutputLine> {
        let lines = self.0.lock().unwrap();
        if lines.back().is_none_or(|line| line.sequence <= after) {
            return Vec::new();
        }
        lines
            .iter()
            .filter(|line| line.sequence > after)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_is_bounded_and_removes_signed_urls() {
        let log = OutputLog::default();
        for _ in 0..CAPACITY {
            log.push("a", "first job");
        }
        log.push("b", "ERROR: https://cdn.example/media?sig=secret HTTP 403");
        let lines = log.since(0);
        assert_eq!(lines.len(), CAPACITY);
        assert_eq!(lines[0].sequence, 2);
        let last = lines.last().unwrap();
        assert_eq!(last.source, "b");
        assert_eq!(last.text, "ERROR: [media URL] HTTP 403");
    }
}
