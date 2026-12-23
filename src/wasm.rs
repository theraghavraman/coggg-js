//! WebAssembly.

use crate::heap::Marker;
use crate::vm::Vm;

#[derive(Default)]
pub struct Store {}

impl Store {
    pub fn trace(&self, _: &mut Marker) {}
}

#[derive(Debug)]
pub enum WasmObj {}

impl WasmObj {
    pub fn trace(&self, _: &mut Marker) {}
}

pub fn setup(_: &mut Vm) {}
