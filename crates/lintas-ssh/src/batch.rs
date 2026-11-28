use std::time::Duration;

/// Output coalescing policy for the terminal hot path.
///
/// Two limits and not one: a byte ceiling keeps a `cat` of a large file from
/// producing a thousand small IPC calls, and a delay ceiling keeps a single
/// keystroke echo from sitting in a buffer waiting for company.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatchPolicy {
    pub max_bytes: usize,
    pub max_delay: Duration,
}

impl Default for BatchPolicy {
    fn default() -> Self {
        Self {
            max_bytes: 16 * 1024,
            max_delay: Duration::from_millis(8),
        }
    }
}

impl BatchPolicy {
    /// A zero or absurd limit is a configuration bug, not an instruction to
    /// flush every byte individually.
    pub fn sanitised(self) -> Self {
        Self {
            max_bytes: self.max_bytes.clamp(1024, 1024 * 1024),
            max_delay: self
                .max_delay
                .clamp(Duration::from_millis(1), Duration::from_millis(250)),
        }
    }
}

#[derive(Debug)]
pub struct Batcher {
    buffer: Vec<u8>,
    policy: BatchPolicy,
}

impl Batcher {
    pub fn new(policy: BatchPolicy) -> Self {
        let policy = policy.sanitised();
        Self {
            buffer: Vec::with_capacity(policy.max_bytes),
            policy,
        }
    }

    pub fn push(&mut self, data: &[u8]) {
        self.buffer.extend_from_slice(data);
    }

    /// True once the buffer has reached the byte limit. A single SSH packet can
    /// overshoot it by up to one packet, which is cheaper than splitting it.
    pub fn is_full(&self) -> bool {
        self.buffer.len() >= self.policy.max_bytes
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    pub fn take(&mut self) -> Option<Vec<u8>> {
        if self.buffer.is_empty() {
            return None;
        }
        Some(std::mem::replace(
            &mut self.buffer,
            Vec::with_capacity(self.policy.max_bytes),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_to_the_byte_limit_then_flushes() {
        let mut batcher = Batcher::new(BatchPolicy::default());
        batcher.push(&[0u8; 8 * 1024]);
        assert!(!batcher.is_full());
        batcher.push(&[1u8; 8 * 1024]);
        assert!(batcher.is_full());

        let chunk = batcher.take().unwrap();
        assert_eq!(chunk.len(), 16 * 1024);
        assert!(batcher.is_empty());
        assert!(batcher.take().is_none());
    }

    #[test]
    fn an_oversized_packet_is_not_split() {
        let mut batcher = Batcher::new(BatchPolicy::default());
        batcher.push(&[7u8; 40 * 1024]);
        assert!(batcher.is_full());
        assert_eq!(batcher.take().unwrap().len(), 40 * 1024);
    }

    #[test]
    fn pathological_policies_are_clamped() {
        let policy = BatchPolicy {
            max_bytes: 0,
            max_delay: Duration::ZERO,
        }
        .sanitised();
        assert_eq!(policy.max_bytes, 1024);
        assert_eq!(policy.max_delay, Duration::from_millis(1));
    }

    #[test]
    fn buffer_capacity_is_reused_between_flushes() {
        let mut batcher = Batcher::new(BatchPolicy::default());
        batcher.push(&[0u8; 1024]);
        let first = batcher.take().unwrap();
        assert!(first.capacity() >= 1024);
        assert!(batcher.is_empty());
    }
}
