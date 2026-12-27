use backup::{BackupId, BackupLog, Destination, Failure, LogError, Run, RunState};
use kernel::IdGenerator;
use time::macros::datetime;

use crate::SequentialIds;

type Outcome = Result<(), LogError>;

#[macro_export]
macro_rules! backup_log_contract {
    ($store:expr) => {
        $crate::backup_log_contract!(
            @cases $store;
            registra_o_ciclo_e_a_data_do_ultimo_concluido,
            execucao_abandonada_e_interrompida_so_no_mesmo_destino,
            execucao_repetida_ou_desconhecida_e_recusada
        );
    };
    (@cases $store:expr; $($case:ident),+) => {$(
        #[test]
        fn $case() -> Result<(), ::backup::LogError> {
            let (open, _guard) = $store;
            $crate::contract::backup_log::$case(&open)
        }
    )+};
}

fn id(ids: &SequentialIds) -> BackupId {
    BackupId::from(ids.next_id())
}

pub fn registra_o_ciclo_e_a_data_do_ultimo_concluido<L: BackupLog>(open: &dyn Fn() -> L) -> Outcome {
    let log = open();
    let ids = SequentialIds::default();
    let (first, second, third) = (id(&ids), id(&ids), id(&ids));
    let start = datetime!(2026-03-01 10:00 UTC);
    let end = datetime!(2026-03-01 10:05:00.250 UTC);
    assert_eq!(log.last_completed(Destination::Folder)?, None);

    log.begin(first, Destination::Folder, start)?;
    log.complete(first, end)?;
    log.begin(second, Destination::Folder, datetime!(2026-03-02 10:00 UTC))?;
    log.fail(second, Failure::Full, datetime!(2026-03-02 10:01 UTC))?;
    log.begin(third, Destination::Drive, datetime!(2026-03-03 10:00 UTC))?;

    let log = open();
    assert_eq!(log.last_completed(Destination::Folder)?, Some(end));
    assert_eq!(log.last_completed(Destination::Drive)?, None);
    let runs = log.runs()?;
    assert_eq!(
        runs[0],
        Run {
            id: first,
            destination: Destination::Folder,
            state: RunState::Completed,
            started_at: start,
            finished_at: Some(end),
        }
    );
    assert_eq!(runs[1].state, RunState::Failed(Failure::Full));
    assert_eq!((runs[2].state, runs[2].finished_at), (RunState::Running, None));
    Ok(())
}

pub fn execucao_abandonada_e_interrompida_so_no_mesmo_destino<L: BackupLog>(open: &dyn Fn() -> L) -> Outcome {
    let log = open();
    let ids = SequentialIds::default();
    let at = datetime!(2026-03-01 10:00 UTC);
    log.begin(id(&ids), Destination::Folder, at)?;
    log.begin(id(&ids), Destination::Drive, at)?;

    log.interrupt_running(Destination::Folder, at)?;

    let states: Vec<RunState> = log.runs()?.iter().map(|run| run.state).collect();
    assert_eq!(states, [RunState::Failed(Failure::Interrupted), RunState::Running]);
    Ok(())
}

pub fn execucao_repetida_ou_desconhecida_e_recusada<L: BackupLog>(open: &dyn Fn() -> L) -> Outcome {
    let log = open();
    let ids = SequentialIds::default();
    let (known, unknown) = (id(&ids), id(&ids));
    let at = datetime!(2026-03-01 10:00 UTC);
    log.begin(known, Destination::Folder, at)?;

    assert!(log.begin(known, Destination::Folder, at).is_err());
    assert!(log.complete(unknown, at).is_err());
    assert_eq!(log.runs()?.len(), 1);
    Ok(())
}
