use adapter_system::{Instance, request_focus};

#[test]
fn only_one_holder_per_folder_and_the_lock_is_released_with_it() {
    let folder = tempfile::tempdir().expect("tempdir");
    let first = Instance::acquire(folder.path()).expect("acquire").expect("free");
    assert!(Instance::acquire(folder.path()).expect("acquire").is_none());
    let other = tempfile::tempdir().expect("tempdir");
    assert!(Instance::acquire(other.path()).expect("acquire").is_some());
    drop(first);
    assert!(Instance::acquire(folder.path()).expect("acquire").is_some());
}

#[test]
fn focus_request_is_consumed_once() {
    let folder = tempfile::tempdir().expect("tempdir");
    let instance = Instance::acquire(folder.path()).expect("acquire").expect("free");
    assert!(!instance.take_focus_request());
    request_focus(folder.path()).expect("request");
    assert!(instance.take_focus_request());
    assert!(!instance.take_focus_request());
}

#[test]
fn request_left_by_a_closed_instance_is_discarded() {
    let folder = tempfile::tempdir().expect("tempdir");
    request_focus(folder.path()).expect("request");
    let instance = Instance::acquire(folder.path()).expect("acquire").expect("free");
    assert!(!instance.take_focus_request());
}
