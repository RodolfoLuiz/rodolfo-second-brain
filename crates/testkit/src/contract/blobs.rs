use std::sync::Barrier;
use std::thread;

use kernel::{BlobError, BlobStore, Sha256};

type Outcome = Result<(), BlobError>;

const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

#[macro_export]
macro_rules! blob_store_contract {
    ($store:expr) => {
        $crate::blob_store_contract!(
            @cases $store;
            guarda_pelo_sha256_e_devolve_os_bytes,
            conteudo_repetido_e_simultaneo_tem_um_so_endereco,
            conteudo_inexistente
        );
    };
    (@cases $store:expr; $($case:ident),+) => {$(
        #[test]
        fn $case() -> Result<(), ::kernel::BlobError> {
            let (open, _guard) = $store;
            $crate::contract::blobs::$case(&open)
        }
    )+};
}

pub fn guarda_pelo_sha256_e_devolve_os_bytes<B: BlobStore>(open: &dyn Fn() -> B) -> Outcome {
    let store = open();

    let hash = store.put(b"abc")?;

    assert_eq!(hash.to_string(), ABC);
    assert_eq!(store.get(hash)?, b"abc");
    Ok(())
}

pub fn conteudo_repetido_e_simultaneo_tem_um_so_endereco<B: BlobStore>(open: &dyn Fn() -> B) -> Outcome {
    const WRITERS: usize = 8;
    let store = open();
    for round in 0..10_u8 {
        let content = vec![round; 256 * 1024];
        let start = Barrier::new(WRITERS);
        let hashes: Result<Vec<Sha256>, BlobError> = thread::scope(|scope| {
            let writers: Vec<_> = (0..WRITERS)
                .map(|_| {
                    let (store, start, content) = (&store, &start, &content);
                    scope.spawn(move || {
                        start.wait();
                        store.put(content)
                    })
                })
                .collect();
            writers
                .into_iter()
                .map(|writer| writer.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                .collect()
        });
        let hashes = hashes?;

        assert!(hashes.iter().all(|hash| *hash == hashes[0]));
        assert_eq!(store.put(&content)?, hashes[0]);
        assert_eq!(store.get(hashes[0])?, content);
    }
    Ok(())
}

pub fn conteudo_inexistente<B: BlobStore>(open: &dyn Fn() -> B) -> Outcome {
    let absent = Sha256::from_bytes([7; 32]);

    assert_eq!(open().get(absent), Err(BlobError::NotFound));
    Ok(())
}
