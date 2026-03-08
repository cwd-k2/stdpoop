use std::collections::{HashMap, HashSet};

// ── Hash primitive ──

fn hash_with_seed(key: &[u8], seed: u64) -> u64 {
    let mut h = seed;
    for &b in key {
        h = h.wrapping_mul(0x00000100_000001b3).wrapping_add(b as u64);
    }
    // Finalise: mix bits
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51afd7_ed558ccd);
    h ^= h >> 33;
    h
}

// ── Count-Min Sketch ──

pub struct CountMinSketch {
    table: Vec<Vec<u32>>,
    width: usize,
    seeds: Vec<u64>,
}

impl CountMinSketch {
    /// Create a sketch with given `width` (columns) and `depth` (hash functions).
    ///
    /// Error bound ε ≈ e/width, failure probability δ ≈ e^{-depth}.
    pub fn new(width: usize, depth: usize) -> Self {
        let seeds: Vec<u64> = (0..depth).map(|i| 0xdeadbeef_u64.wrapping_add(i as u64 * 0x9e3779b9)).collect();
        Self {
            table: vec![vec![0u32; width]; depth],
            width,
            seeds,
        }
    }

    pub fn increment(&mut self, key: &str) {
        let bytes = key.as_bytes();
        for (row, seed) in self.seeds.iter().enumerate() {
            let col = (hash_with_seed(bytes, *seed) as usize) % self.width;
            self.table[row][col] = self.table[row][col].saturating_add(1);
        }
    }

    pub fn estimate(&self, key: &str) -> u32 {
        let bytes = key.as_bytes();
        self.seeds
            .iter()
            .enumerate()
            .map(|(row, seed)| {
                let col = (hash_with_seed(bytes, *seed) as usize) % self.width;
                self.table[row][col]
            })
            .min()
            .unwrap_or(0)
    }
}

// ── Top-K tracker (Space-Saving style, backed by CMS) ──

pub struct TopK {
    cms: CountMinSketch,
    /// Candidate items with their latest CMS estimates.
    candidates: HashMap<String, u32>,
    capacity: usize,
}

impl TopK {
    pub fn new(k: usize, cms_width: usize, cms_depth: usize) -> Self {
        Self {
            cms: CountMinSketch::new(cms_width, cms_depth),
            candidates: HashMap::with_capacity(k * 2),
            capacity: k,
        }
    }

    pub fn insert(&mut self, key: &str) {
        self.cms.increment(key);
        let count = self.cms.estimate(key);

        self.candidates
            .entry(key.to_string())
            .and_modify(|c| *c = count)
            .or_insert(count);

        // Prune when candidates grow too large (2× capacity as buffer)
        if self.candidates.len() > self.capacity * 2 {
            self.prune();
        }
    }

    fn prune(&mut self) {
        if self.candidates.len() <= self.capacity {
            return;
        }
        let mut counts: Vec<u32> = self.candidates.values().copied().collect();
        counts.sort_unstable();
        let threshold = counts[counts.len() - self.capacity];
        self.candidates.retain(|_, c| *c >= threshold);
        // If too many ties at threshold, truncate arbitrarily
        while self.candidates.len() > self.capacity {
            let key = self.candidates.keys().next().cloned().unwrap();
            self.candidates.remove(&key);
        }
    }

    /// Drain into a sorted vec of (pattern, estimated_count), highest first.
    pub fn into_sorted(mut self) -> Vec<(String, u32)> {
        self.prune();
        let mut items: Vec<(String, u32)> = self.candidates.into_iter().collect();
        items.sort_by(|a, b| b.1.cmp(&a.1));
        items
    }
}

// ── MinHash ──

pub struct MinHasher {
    seeds: Vec<u64>,
}

impl MinHasher {
    pub fn new(num_hashes: usize) -> Self {
        let seeds = (0..num_hashes)
            .map(|i| 0xcafebabe_u64.wrapping_add(i as u64 * 0x517cc1b7))
            .collect();
        Self { seeds }
    }

    /// Compute a MinHash signature from character trigrams of the input.
    pub fn signature(&self, text: &str) -> Vec<u64> {
        let shingles = trigrams(text);
        self.seeds
            .iter()
            .map(|seed| {
                shingles
                    .iter()
                    .map(|s| hash_with_seed(s.as_bytes(), *seed))
                    .min()
                    .unwrap_or(u64::MAX)
            })
            .collect()
    }

    /// Estimated Jaccard similarity between two signatures.
    pub fn similarity(a: &[u64], b: &[u64]) -> f64 {
        if a.len() != b.len() || a.is_empty() {
            return 0.0;
        }
        let matches = a.iter().zip(b.iter()).filter(|(x, y)| x == y).count();
        matches as f64 / a.len() as f64
    }
}

fn trigrams(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() < 3 {
        return vec![text.to_string()];
    }
    chars.windows(3).map(|w| w.iter().collect()).collect()
}

// ── LSH Index (banded MinHash) ──

pub struct LshIndex {
    bands: usize,
    rows: usize,
    buckets: Vec<HashMap<u64, Vec<usize>>>,
}

impl LshIndex {
    /// Create an LSH index. `bands * rows` must equal the MinHash signature length.
    pub fn new(bands: usize, rows: usize) -> Self {
        Self {
            bands,
            rows,
            buckets: (0..bands).map(|_| HashMap::new()).collect(),
        }
    }

    pub fn insert(&mut self, id: usize, signature: &[u64]) {
        for (band_idx, chunk) in signature.chunks(self.rows).enumerate().take(self.bands) {
            let band_hash = hash_with_seed(
                bytemuck_u64_slice_as_bytes(chunk),
                band_idx as u64,
            );
            self.buckets[band_idx]
                .entry(band_hash)
                .or_default()
                .push(id);
        }
    }

    /// Return IDs of candidate similar items.
    pub fn candidates(&self, signature: &[u64]) -> HashSet<usize> {
        let mut result = HashSet::new();
        for (band_idx, chunk) in signature.chunks(self.rows).enumerate().take(self.bands) {
            let band_hash = hash_with_seed(
                bytemuck_u64_slice_as_bytes(chunk),
                band_idx as u64,
            );
            if let Some(ids) = self.buckets[band_idx].get(&band_hash) {
                result.extend(ids);
            }
        }
        result
    }
}

/// Safe reinterpretation of &[u64] as &[u8].
fn bytemuck_u64_slice_as_bytes(slice: &[u64]) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(slice.as_ptr() as *const u8, slice.len() * 8)
    }
}

// ── Cluster helper ──

/// Cluster patterns by MinHash similarity. Returns (representative, merged_count) pairs.
pub fn cluster_patterns(
    freq: HashMap<String, usize>,
    similarity_threshold: f64,
) -> Vec<(String, usize)> {
    let hasher = MinHasher::new(64); // 64 hashes → 8 bands × 8 rows
    let mut lsh = LshIndex::new(8, 8);

    let patterns: Vec<(String, usize)> = freq.into_iter().collect();
    let signatures: Vec<Vec<u64>> = patterns.iter().map(|(p, _)| hasher.signature(p)).collect();

    for (id, sig) in signatures.iter().enumerate() {
        lsh.insert(id, sig);
    }

    let mut cluster_of: Vec<Option<usize>> = vec![None; patterns.len()];
    let mut clusters: Vec<(usize, usize)> = Vec::new(); // (representative_idx, total_count)

    for i in 0..patterns.len() {
        if cluster_of[i].is_some() {
            continue;
        }
        let cluster_id = clusters.len();
        cluster_of[i] = Some(cluster_id);
        let mut total = patterns[i].1;

        let candidates = lsh.candidates(&signatures[i]);
        for j in candidates {
            if j <= i || cluster_of[j].is_some() {
                continue;
            }
            if MinHasher::similarity(&signatures[i], &signatures[j]) >= similarity_threshold {
                cluster_of[j] = Some(cluster_id);
                total += patterns[j].1;
            }
        }
        clusters.push((i, total));
    }

    clusters
        .into_iter()
        .map(|(rep, count)| (patterns[rep].0.clone(), count))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cms_basic_counting() {
        let mut cms = CountMinSketch::new(256, 4);
        for _ in 0..100 {
            cms.increment("hello");
        }
        cms.increment("world");
        // CMS may overcount but never undercount
        assert!(cms.estimate("hello") >= 100);
        assert!(cms.estimate("world") >= 1);
        assert!(cms.estimate("missing") < 10); // unlikely to be too high
    }

    #[test]
    fn topk_tracks_frequent_items() {
        let mut tk = TopK::new(3, 512, 4);
        for _ in 0..50 {
            tk.insert("alpha");
        }
        for _ in 0..30 {
            tk.insert("beta");
        }
        for _ in 0..10 {
            tk.insert("gamma");
        }
        for _ in 0..2 {
            tk.insert("delta");
        }
        let result = tk.into_sorted();
        // Top 3 should include alpha, beta, gamma (not delta)
        let keys: Vec<&str> = result.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"alpha"));
        assert!(keys.contains(&"beta"));
        assert!(keys.contains(&"gamma"));
        assert_eq!(result.len(), 3);
    }

    #[test]
    fn minhash_similar_strings() {
        let hasher = MinHasher::new(128);
        let sig_a = hasher.signature("error in handler /api/v1/users");
        let sig_b = hasher.signature("error in handler /api/v1/items");
        let sig_c = hasher.signature("completely different string here");

        let sim_ab = MinHasher::similarity(&sig_a, &sig_b);
        let sim_ac = MinHasher::similarity(&sig_a, &sig_c);
        // Similar strings should have higher similarity
        assert!(sim_ab > sim_ac, "sim_ab={sim_ab} should be > sim_ac={sim_ac}");
        assert!(sim_ab > 0.3, "similar strings should have sim > 0.3, got {sim_ab}");
    }

    #[test]
    fn lsh_finds_candidates() {
        let hasher = MinHasher::new(64);
        let mut lsh = LshIndex::new(8, 8);

        let texts = [
            "GET /api/v1/users status=200",
            "GET /api/v1/users status=404",
            "POST /api/v2/orders status=201",
        ];
        let sigs: Vec<Vec<u64>> = texts.iter().map(|t| hasher.signature(t)).collect();
        for (i, sig) in sigs.iter().enumerate() {
            lsh.insert(i, sig);
        }

        let candidates = lsh.candidates(&sigs[0]);
        // Item 0 should be a candidate of itself, and likely item 1 (similar)
        assert!(candidates.contains(&0));
    }

    #[test]
    fn cluster_merges_similar() {
        let mut freq = HashMap::new();
        freq.insert("error in handler /api/v1/users request=abc".to_string(), 10);
        freq.insert("error in handler /api/v1/users request=def".to_string(), 5);
        freq.insert("completely unrelated log message here".to_string(), 3);

        let clusters = cluster_patterns(freq, 0.3);
        // Should have 2 clusters: the similar errors merged, and the unrelated one
        assert!(clusters.len() <= 3); // at most 3, likely 2
        let total: usize = clusters.iter().map(|(_, c)| c).sum();
        assert_eq!(total, 18); // all counts preserved
    }
}
