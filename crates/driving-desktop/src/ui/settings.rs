use dioxus::prelude::*;

use super::controller::focus;
use super::{Action, Boot, Ctl, Screen};

const SHORTCUTS: [(&str, &str); 24] = [
    ("Ctrl+1 a Ctrl+5", "Estudos, Projetos, Revisão, Busca e Configurações"),
    ("Tab e Shift+Tab", "Ir para o próximo controle ou o anterior"),
    ("Enter ou Espaço", "Acionar o controle em foco"),
    ("Ctrl+N", "Nova nota no estudo ou projeto atual"),
    ("Ctrl+P", "Localizar nota pelo título"),
    ("Ctrl+E", "Alternar entre editar e visualizar"),
    ("Ctrl+S", "Salvar agora (o app também salva sozinho)"),
    ("Ctrl+Enter", "Seguir a ligação sob o cursor; no card, salvar"),
    ("Ctrl+L", "Livros do estudo atual"),
    ("← → PageUp PageDown Espaço", "No livro: voltar e avançar a página"),
    ("T, M, Ctrl+F", "No livro: sumário, marcações e busca"),
    ("+ e -", "No livro: tamanho da letra"),
    ("F11", "No livro: modo foco; Esc sai"),
    ("F6", "Com livro e aula abertos: alternar entre os dois"),
    ("B", "No livro: marcar ou desmarcar a página"),
    (
        "1 a 4",
        "Com um trecho selecionado: realçar em amarelo, verde, azul ou rosa",
    ),
    ("U", "Com um trecho selecionado: sublinhar"),
    ("N", "Com um trecho selecionado: escrever uma nota"),
    ("Delete", "Com uma marcação escolhida no texto: remover"),
    ("Espaço ou Enter", "Na revisão: mostrar a resposta; depois, Bom"),
    ("1 a 4", "Na revisão: Errei, Difícil, Bom ou Fácil"),
    ("U", "Na revisão: desfazer a última resposta"),
    ("Esc", "Fechar o que estiver aberto ou voltar"),
    ("F1", "Abrir esta tela"),
];

#[component]
pub fn Settings() -> Element {
    let ctl = use_context::<Ctl>();
    let about = use_context::<Boot>().about;
    let current = ctl.text_size();
    rsx! {
        div { class: "page",
            h1 { "Configurações" }
            div { class: "row",
                label { r#for: "text-size", "Tamanho do texto das notas" }
                select {
                    id: "text-size",
                    onmounted: focus,
                    onchange: move |event| {
                        if let Ok(pixels) = event.value().parse() {
                            ctl.set_text_size(pixels);
                        }
                    },
                    for (pixels, name) in [(13u8, "Pequeno"), (15, "Normal"), (18, "Grande")] {
                        option { key: "{pixels}", value: "{pixels}", selected: current == pixels, "{name}" }
                    }
                }
            }
            super::llm::LlmSection {}
            super::model::ModelSection {}
            h2 { "Backup" }
            div { class: "row",
                button { id: "open-backup", onclick: move |_| ctl.request(Action::Go(Screen::Backup)),
                    "Backup e restauração" }
            }
            h2 { "Agenda" }
            div { class: "row",
                button { id: "open-calendar", onclick: move |_| ctl.request(Action::Go(Screen::Calendar)),
                    "Agenda do Google" }
            }
            h2 { "Atalhos" }
            dl {
                for (keys, meaning) in SHORTCUTS {
                    dt { kbd { "{keys}" } }
                    dd { "{meaning}" }
                }
            }
            h2 { "Sobre" }
            dl {
                dt { "Versão" }
                dd { "{about.version}" }
                dt { "Dados" }
                dd { "{about.data_folder.display()}" }
                dt { "Registros" }
                dd { "{about.log_folder.display()}" }
            }
        }
    }
}
