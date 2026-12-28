//! The engine's allocator as the one of a whole program, from its first
//! allocation on, which is how `cjs` and the browser use it.
#![cfg(feature = "jit")]

use coggg_js::vm::Vm;
use std::collections::HashMap;

#[global_allocator]
static MEMORY: coggg_js::alloc::Quick = coggg_js::alloc::Quick;

/// On macOS a program ended before `main` when the allocator took a lock that
/// allocates itself.
#[test]
fn a_program_starts_and_runs_on_it() {
    let mut vm = Vm::new();
    let v = vm
        .run_script("[1, 2, 3].map(x => x * 2).join()", "test.js")
        .unwrap_or_else(|_| panic!("the script failed"));
    assert_eq!(vm.inspect(&v), "'2,4,6'");
}

/// Blocks that one thread takes and another gives back go through the lists
/// for all, so that many threads wait for the lock at once.
#[test]
fn threads_pass_blocks_to_each_other() {
    let (send, take) = std::sync::mpsc::channel::<Vec<Box<[u8]>>>();
    std::thread::scope(|s| {
        for t in 0..8u8 {
            let send = send.clone();
            s.spawn(move || {
                for round in 0..20usize {
                    let blocks = (0..4000)
                        .map(|i| vec![t; (i * 7 + round) % 512 + 1].into_boxed_slice())
                        .collect();
                    send.send(blocks).unwrap();
                }
            });
        }
        drop(send);
        let mut seen: HashMap<u8, usize> = HashMap::new();
        for blocks in take {
            for b in blocks {
                assert!(b.iter().all(|x| *x == b[0]), "a block has two owners");
                *seen.entry(b[0]).or_default() += 1;
            }
        }
        assert_eq!(seen.len(), 8);
        assert!(seen.values().all(|n| *n == 80_000));
    });
}

/// What threads used is there for those that come after them.
#[cfg(target_os = "linux")]
#[test]
fn threads_that_ended_leave_their_memory_to_others() {
    let used = || {
        let all = std::fs::read_to_string("/proc/self/statm").unwrap();
        let pages = all.split(' ').nth(1).unwrap();
        pages.parse::<usize>().unwrap() * 4096
    };
    // Eight at a time, some of which need more than others.
    let round = |n: usize| {
        let all = std::sync::Barrier::new(8);
        let all = &all;
        std::thread::scope(|s| {
            for t in 0..8 {
                s.spawn(move || {
                    let many = (t + n) % 8 * 40_000;
                    let mut blocks = Vec::with_capacity(280_000);
                    blocks.extend((0..many).map(|_| Box::new([1u8; 48])));
                    all.wait();
                    drop(blocks);
                });
            }
        });
    };
    (0..5).for_each(round);
    let before = used();
    (0..100).for_each(round);
    let more = used().saturating_sub(before);
    assert!(more < 50 << 20, "{} MB more", more >> 20);
}
