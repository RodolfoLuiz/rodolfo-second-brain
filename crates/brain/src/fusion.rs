use std::collections::BTreeMap;

pub const RRF_K: f64 = 60.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Fused<T> {
    pub item: T,
    pub score: f64,
}

pub fn fuse<T: Ord + Clone>(rankings: &[Vec<T>]) -> Vec<Fused<T>> {
    let mut ranks: BTreeMap<&T, Vec<usize>> = BTreeMap::new();
    for ranking in rankings {
        let mut rank = 0;
        for (position, item) in ranking.iter().enumerate() {
            if !ranking[..position].contains(item) {
                rank += 1;
                ranks.entry(item).or_default().push(rank);
            }
        }
    }
    let mut fused: Vec<Fused<T>> = ranks
        .into_iter()
        .map(|(item, mut ranks)| {
            // Float addition is not associative.
            ranks.sort_unstable();
            let score = ranks.iter().map(|rank| 1.0 / (RRF_K + *rank as f64)).sum();
            Fused {
                item: item.clone(),
                score,
            }
        })
        .collect();
    fused.sort_by(|one, other| other.score.total_cmp(&one.score));
    fused
}
