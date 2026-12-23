//! In place of machine code where there is none: nothing is ever hot.

use crate::code::Cache;
use crate::heap::Marker;
use crate::run::Flow;
use crate::vm::{Res, Vm};

#[derive(Debug, Default)]
pub struct CodeJit;

impl CodeJit {
    #[inline(always)]
    pub fn round(&self) -> bool {
        false
    }
    #[inline(always)]
    pub fn called(&self) -> bool {
        false
    }
    #[inline(always)]
    pub fn seen(&self, _: u32, _: Cache) {}
    pub fn callable(&self, _: bool, _: bool) {}
}

#[derive(Default)]
pub struct Jit {
    pub back: usize,
}

impl Jit {
    pub fn turn_off(&mut self) {}
    pub fn is_on(&self) -> bool {
        false
    }
    pub fn trace(&self, _: &mut Marker) {}
}

impl Vm {
    pub(crate) fn note_math(&mut self) {}
    pub(crate) fn hot(&mut self, _: usize) -> Option<usize> {
        None
    }
    pub(crate) fn run_native(&mut self, _: usize) -> Res<Flow> {
        Ok(Flow::Reload)
    }
    #[inline(always)]
    pub(crate) fn odd(&mut self, _: usize) {}
}
