#![cfg(test)]

use brain::{MAX_TERMS, RRF_K, fuse, terms};

fn items(fused: &[brain::Fused<u32>]) -> Vec<u32> {
    fused.iter().map(|one| one.item).collect()
}

#[test]
fn the_score_is_the_sum_of_reciprocal_ranks_with_k_60() {
    assert_eq!(RRF_K, 60.0);

    let fused = fuse(&[vec![1, 2, 3], vec![3, 1]]);

    assert_eq!(items(&fused), [1, 3, 2]);
    assert_eq!(fused[0].score, 1.0 / 61.0 + 1.0 / 62.0);
    assert_eq!(fused[1].score, 1.0 / 61.0 + 1.0 / 63.0);
    assert_eq!(fused[2].score, 1.0 / 62.0);
}

#[test]
fn equal_scores_are_ordered_by_the_item_whatever_the_order_of_the_lists() {
    let one = fuse(&[vec![7, 5], vec![2, 9]]);
    let other = fuse(&[vec![2, 9], vec![7, 5]]);

    assert_eq!(items(&one), [2, 7, 5, 9]);
    assert_eq!(one, other);
}

#[test]
fn an_item_repeated_in_a_list_counts_once_and_nothing_fuses_to_nothing() {
    let fused = fuse(&[vec![4, 4, 8]]);

    assert_eq!(items(&fused), [4, 8]);
    assert_eq!(fused[0].score, 1.0 / 61.0);
    assert_eq!(fused[1].score, 1.0 / 62.0);
    assert!(fuse::<u32>(&[]).is_empty());
    assert!(fuse::<u32>(&[Vec::new()]).is_empty());
}

#[test]
fn a_question_becomes_plain_terms_without_repetition() {
    assert_eq!(
        terms("O que é a atenção? A ATENÇÃO!"),
        ["O", "que", "é", "a", "atenção?", "ATENÇÃO!"]
    );
    assert_eq!(terms("l'attention d’une tête"), ["l", "attention", "d", "une", "tête"]);
    assert_eq!(
        terms("bge-m3 \"busca exata\" e.g."),
        ["bge-m3", "busca", "exata", "e.g."]
    );
    assert_eq!(terms("a\u{0}b\tc\nd"), ["a", "b", "c", "d"]);
}

#[test]
fn a_question_of_symbols_only_has_no_terms_and_a_huge_one_is_capped() {
    for question in ["", "   ", "\"", "* ^ ( ) - + : , . ! ?", "“”…—"] {
        assert!(terms(question).is_empty(), "{question:?}");
    }
    let huge: Vec<String> = (0..500).map(|index| format!("t{index}")).collect();
    assert_eq!(terms(&huge.join(" ")).len(), MAX_TERMS);
}

#[test]
fn a_ligature_is_also_asked_for_spelled_out_and_the_other_way_round() {
    assert_eq!(terms("cœur"), ["cœur", "coeur"]);
    assert_eq!(terms("Coeur ex-æquo"), ["Coeur", "ex-æquo", "Cœur", "ex-aequo"]);
    assert_eq!(terms("cœur coeur"), ["cœur", "coeur"]);
}
