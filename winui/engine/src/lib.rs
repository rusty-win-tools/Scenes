// The classic image and recovery modules use only this shared storage helper.
extern crate self as pulse_ui;
pub mod store;
pub use store::save;
#[path = r"..\..\..\src\apply.rs"]
pub mod apply;
#[path = r"..\..\..\src\native.rs"]
pub mod native;
#[path = r"..\..\..\src\pictures.rs"]
pub mod pictures;
#[path = r"..\..\..\src\scene.rs"]
pub mod scene;
