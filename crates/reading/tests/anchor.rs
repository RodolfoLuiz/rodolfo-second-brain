#![cfg(test)]

use reading::{Anchor, Location, Passage, locate, quote_matches};

fn anchor(quote: &str, before: &str, after: &str) -> Anchor {
    Anchor::new("epubcfi(/6/4)".parse().expect("cfi"), quote, before, after, "I")
}

fn found(section: &str, anchor: &Anchor) -> String {
    match locate(&[section], anchor) {
        Location::Found(Passage { section: 0, range }) => section[range].to_owned(),
        other => panic!("{other:?}"),
    }
}

fn starts(location: Location) -> Vec<(usize, usize)> {
    match location {
        Location::Ambiguous(passages) => passages.iter().map(|p| (p.section, p.range.start)).collect(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn contexto_e_cortado_em_sessenta_e_quatro_caracteres_inteiros() {
    let long = "ção€".repeat(40);
    let cut = anchor("x", &long, &long);

    assert_eq!(cut.before().chars().count(), 64);
    assert_eq!(cut.after().chars().count(), 64);
    assert!(long.ends_with(cut.before()));
    assert!(long.starts_with(cut.after()));
    let short = anchor("x", "é", "à");
    assert_eq!((short.before(), short.after()), ("é", "à"));
}

#[test]
fn citacao_e_achada_apesar_de_quebras_de_linha_e_espacos() {
    let section = "Uma noite dessas,\n    vindo da cidade\r\npara o Engenho\u{a0}Novo, encontrei.";
    let quote = anchor(
        "vindo da cidade para o Engenho Novo",
        "Uma noite dessas, ",
        ", encontrei.",
    );

    assert_eq!(found(section, &quote), "vindo da cidade\r\npara o Engenho\u{a0}Novo");
}

#[test]
fn espacos_nas_pontas_da_citacao_nao_atrapalham() {
    let quote = anchor("  ação\n", "a", "b");

    assert_eq!(found("uma ação rápida", &quote), "ação");
}

#[test]
fn citacao_repetida_e_decidida_pelo_contexto() {
    let section = "O menino disse sim ao pai. Depois a menina disse sim à mãe.";
    let second = anchor("disse sim", "Depois a menina ", " à mãe.");

    let Location::Found(passage) = locate(&[section], &second) else {
        panic!("not found");
    };

    assert_eq!(passage.range.start, section.rfind("disse sim").expect("quote"));
}

#[test]
fn contexto_completo_em_um_so_lugar_decide_mesmo_por_pouco() {
    let section = "1 era assim o refrão. 2 era assim o refrão.";
    let second = anchor("o refrão", "2 era assim ", ".");

    let Location::Found(passage) = locate(&[section], &second) else {
        panic!("not found");
    };

    assert_eq!(passage.range.start, section.rfind("o refrão").expect("quote"));
}

#[test]
fn citacao_repetida_sem_desempate_nao_e_escolhida() {
    let section = "bis de novo. bis de novo. bis de novo.";
    let lost = anchor("de novo", "outra coisa ", " nada disso");

    let first = locate(&[section], &lost);

    assert_eq!(starts(first.clone()), vec![(0, 4), (0, 17), (0, 30)]);
    assert_eq!(locate(&[section], &lost), first);
    let identical = anchor("de novo", "bis ", ".");
    assert_eq!(starts(locate(&[section], &identical)).len(), 3);
    let bare = anchor("de novo", "", "");
    assert_eq!(starts(locate(&[section], &bare)).len(), 3);
}

#[test]
fn vantagem_pequena_de_contexto_parcial_continua_ambigua() {
    let section = "xx a chave yy. zz a chave ww.";
    let lost = anchor("a chave", "texto que mudou x ", " q");

    assert_eq!(starts(locate(&[section], &lost)).len(), 2);
}

#[test]
fn citacao_sobreposta_conta_cada_ocorrencia() {
    let lost = anchor("ha ha", "", "");

    assert_eq!(starts(locate(&["ha ha ha"], &lost)), vec![(0, 0), (0, 3)]);
}

#[test]
fn livro_com_varias_secoes_indica_a_secao() {
    let sections = ["prefácio sem nada", "aqui está a frase procurada."];
    let quote = anchor("a frase procurada", "aqui está ", ".");

    let Location::Found(passage) = locate(&sections, &quote) else {
        panic!("not found");
    };

    assert_eq!(passage.section, 1);
    assert_eq!(&sections[1][passage.range], "a frase procurada");
    let twice = ["a frase procurada", "a frase procurada"];
    let bare = anchor("a frase procurada", "", "");
    assert_eq!(starts(locate(&twice, &bare)), vec![(0, 0), (1, 0)]);
}

#[test]
fn trecho_ausente_ou_vazio_fica_sem_posicao() {
    assert_eq!(locate(&["outro texto"], &anchor("sumiu", "", "")), Location::Missing);
    assert_eq!(locate(&["outro texto"], &anchor(" \n ", "", "")), Location::Missing);
    assert_eq!(locate(&[], &anchor("sumiu", "", "")), Location::Missing);
}

#[test]
fn texto_na_posicao_salva_e_conferido_com_a_citacao() {
    let quote = anchor("duas  palavras", "", "");

    assert!(quote_matches("duas\npalavras", &quote));
    assert!(!quote_matches("duas palavra", &quote));
    assert!(!quote_matches("", &anchor("", "", "")));
}

#[test]
fn depuracao_da_ancora_nao_mostra_o_texto_do_livro() {
    let secret = anchor("segredo", "antes", "depois");

    let shown = format!("{secret:?}");

    for hidden in ["segredo", "antes", "depois"] {
        assert!(!shown.contains(hidden), "{shown}");
    }
}
