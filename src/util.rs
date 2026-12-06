use crate::model::Point;
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;

/// Format `n` into ASCII decimal digits in `buf`, returning the populated slice.
#[inline]
pub fn format_u64(mut n: u64, buf: &mut [u8; 20]) -> &[u8] {
    let mut idx = buf.len();
    loop {
        idx -= 1;
        buf[idx] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    &buf[idx..]
}

/// Memory-bounded FIFO cache enforcing both entry count and byte budget.
pub struct BoundedCache<K, V> {
    map: HashMap<K, (V, usize)>,
    order: VecDeque<K>,
    total_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl<K: Eq + Hash + Clone, V> BoundedCache<K, V> {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            total_bytes: 0,
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
        }
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key).map(|(v, _)| v)
    }

    pub fn insert(&mut self, key: K, value: V, bytes: usize) {
        if let Some((_, old)) = self.map.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old);
            self.order.retain(|k| k != &key);
        }
        while !self.map.is_empty()
            && (self.map.len() >= self.max_entries
                || self.total_bytes.saturating_add(bytes) > self.max_bytes)
        {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some((_, evicted)) = self.map.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(evicted);
            }
        }
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.order.push_back(key.clone());
        self.map.insert(key, (value, bytes));
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&K, &V) -> bool) {
        let mut total = 0usize;
        self.map.retain(|k, (v, bytes)| {
            let kept = keep(k, v);
            if kept {
                total = total.saturating_add(*bytes);
            }
            kept
        });
        self.total_bytes = total;
        self.order.retain(|k| self.map.contains_key(k));
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    #[cfg(test)]
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }
}

pub fn window_size() -> Point {
    let window = web_sys::window().expect("no global `window` exists");
    let w = window
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let h = window
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    Point::new(w, h)
}

/// Round `value` to the nearest multiple of `step`; a non-positive step leaves
/// the value untouched.
pub fn snap_value(value: f64, step: f64) -> f64 {
    if step <= 0.0 {
        value
    } else {
        (value / step).round() * step
    }
}

#[cfg(test)]
mod tests {
    use super::BoundedCache;

    #[test]
    fn bounded_cache_evicts_by_entry_count_and_byte_budget() {
        let mut cache = BoundedCache::new(3, 100);
        cache.insert("a", 1, 40);
        cache.insert("b", 2, 40);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.total_bytes(), 80);

        // Inserting 40 more bytes exceeds the 100-byte cap and evicts "a".
        cache.insert("c", 3, 40);
        assert_eq!(cache.get(&"a"), None);
        assert_eq!(cache.get(&"b"), Some(&2));
        assert_eq!(cache.get(&"c"), Some(&3));
        assert_eq!(cache.total_bytes(), 80);

        // Retain recalculates byte totals cleanly.
        cache.retain(|k, _| *k != "b");
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.total_bytes(), 40);
    }
}
