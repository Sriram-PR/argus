//! Which physical core and Windows CPU numbers an APIC ID belongs to. Windows logs hardware errors
//! by APIC ID, the processor's own numbering, which doesn't match the CPU numbers Windows shows.

use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreType {
    Performance,
    Efficiency,
    /// Not a hybrid processor, or it didn't say.
    Plain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Logical {
    /// Windows' number for it: the bit in an affinity mask.
    pub cpu: usize,
    pub apic: u32,
    /// Shared by the threads of one physical core.
    pub core: u32,
    pub kind: CoreType,
}

/// Every logical processor, read once. Empty if it couldn't be read.
pub fn map() -> &'static [Logical] {
    static MAP: OnceLock<Vec<Logical>> = OnceLock::new();
    MAP.get_or_init(|| std::thread::spawn(read).join().unwrap_or_default())
}

/// Pins this thread to each logical processor in turn and asks it for its IDs. Run on a thread of its
/// own, since it changes that thread's affinity.
fn read() -> Vec<Logical> {
    use core::arch::x86_64::__cpuid_count;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadAffinityMask};
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(usize::BITS as usize);
    let max_leaf = __cpuid_count(0, 0).eax;
    let hybrid = max_leaf >= 7 && (__cpuid_count(7, 0).edx >> 15) & 1 == 1;
    let mut out = vec![];
    for cpu in 0..n {
        // SAFETY: changes only this thread's affinity, to a processor that exists.
        if unsafe { SetThreadAffinityMask(GetCurrentThread(), 1usize << cpu) } == 0 {
            return vec![];
        }
        std::thread::yield_now();
        // Leaf 0xB: x2APIC ID in EDX, and how many low bits of it number the threads within a core.
        // Virtual machines often leave it empty; leaf 1 then gives the older 8-bit APIC ID, one thread per core.
        let topo = if max_leaf >= 0xB { __cpuid_count(0xB, 0) } else { core::arch::x86_64::CpuidResult { eax: 0, ebx: 0, ecx: 0, edx: 0 } };
        let (apic, shift) = if topo.ebx != 0 { (topo.edx, topo.eax & 0x1F) } else { (__cpuid_count(1, 0).ebx >> 24, 0) };
        let kind = if !hybrid {
            CoreType::Plain
        } else {
            match __cpuid_count(0x1A, 0).eax >> 24 {
                0x40 => CoreType::Performance,
                0x20 => CoreType::Efficiency,
                _ => CoreType::Plain,
            }
        };
        out.push(Logical { cpu, apic, core: apic >> shift, kind });
    }
    usable(out)
}

/// The layout only if every processor gave its own ID; otherwise nothing, so findings show the APIC ID
/// instead of naming the wrong core.
fn usable(map: Vec<Logical>) -> Vec<Logical> {
    let unique = map.iter().all(|a| map.iter().filter(|b| b.apic == a.apic).count() == 1);
    if unique {
        map
    } else {
        vec![]
    }
}

/// "P-core 5 (CPUs 10 and 11)" for an APIC ID; cores are counted from 0 within their type, in
/// Windows' CPU order.
pub fn describe(apic: u32, map: &[Logical]) -> Option<String> {
    let me = map.iter().find(|l| l.apic == apic)?;
    let mut cores: Vec<u32> = vec![];
    for l in map.iter().filter(|l| l.kind == me.kind) {
        if !cores.contains(&l.core) {
            cores.push(l.core);
        }
    }
    let index = cores.iter().position(|c| *c == me.core)?;
    let cpus: Vec<String> = map.iter().filter(|l| l.core == me.core && l.kind == me.kind).map(|l| l.cpu.to_string()).collect();
    let name = match me.kind {
        CoreType::Performance => "P-core",
        CoreType::Efficiency => "E-core",
        CoreType::Plain => "core",
    };
    let cpus = match cpus.as_slice() {
        [one] => format!("CPU {one}"),
        [rest @ .., last] => format!("CPUs {} and {last}", rest.join(", ")),
        [] => return None,
    };
    Some(format!("{name} {index} ({cpus})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layout of an i9-14900HX: 8 P-cores with two threads, then 16 E-cores with one.
    fn hx() -> Vec<Logical> {
        let mut v = vec![];
        for i in 0..16 {
            let apic = (i / 2) * 8 + (i % 2);
            v.push(Logical { cpu: i as usize, apic, core: apic >> 1, kind: CoreType::Performance });
        }
        for i in 0..16u32 {
            let apic = 64 + i * 2;
            v.push(Logical { cpu: 16 + i as usize, apic, core: apic >> 1, kind: CoreType::Efficiency });
        }
        v
    }

    #[test]
    fn names_the_core_and_windows_cpus() {
        let m = hx();
        assert_eq!(describe(41, &m).as_deref(), Some("P-core 5 (CPUs 10 and 11)"));
        assert_eq!(describe(33, &m).as_deref(), Some("P-core 4 (CPUs 8 and 9)"));
        assert_eq!(describe(70, &m).as_deref(), Some("E-core 3 (CPU 19)"));
        assert_eq!(describe(200, &m), None);
    }

    fn plain(apics: &[u32], thread_bits: u32) -> Vec<Logical> {
        apics.iter().enumerate().map(|(cpu, &apic)| Logical { cpu, apic, core: apic >> thread_bits, kind: CoreType::Plain }).collect()
    }

    #[test]
    fn non_hybrid_with_gaps_in_the_apic_ids() {
        // Two threads per core, with the APIC IDs of the second group of cores starting at 8.
        let m = plain(&[0, 1, 2, 3, 8, 9, 10, 11], 1);
        assert_eq!(describe(0, &m).as_deref(), Some("core 0 (CPUs 0 and 1)"));
        assert_eq!(describe(9, &m).as_deref(), Some("core 2 (CPUs 4 and 5)"));
        assert_eq!(describe(11, &m).as_deref(), Some("core 3 (CPUs 6 and 7)"));
        assert_eq!(describe(4, &m), None);
    }

    #[test]
    fn one_thread_per_core_and_more_than_two() {
        let m = plain(&[0, 2, 4, 6], 1);
        assert_eq!(describe(4, &m).as_deref(), Some("core 2 (CPU 2)"));
        let m = plain(&[0, 1, 2, 3], 2);
        assert_eq!(describe(2, &m).as_deref(), Some("core 0 (CPUs 0, 1, 2 and 3)"));
    }

    #[test]
    fn nothing_known_nothing_said() {
        assert_eq!(describe(0, &[]), None);
    }

    #[test]
    fn repeated_ids_give_no_layout() {
        // What GitHub's virtual machines report: every processor says it's APIC 0.
        let same = (0..4).map(|cpu| Logical { cpu, apic: 0, core: 0, kind: CoreType::Plain }).collect();
        assert!(usable(same).is_empty());
        let fine: Vec<Logical> = (0..2).map(|cpu| Logical { cpu, apic: cpu as u32, core: cpu as u32, kind: CoreType::Plain }).collect();
        assert_eq!(usable(fine.clone()), fine);
    }

    #[test]
    fn reads_this_machine() {
        // Empty on machines that don't report usable IDs, such as some virtual machines.
        let m = map();
        assert!(m.iter().enumerate().all(|(i, l)| l.cpu == i), "in Windows' CPU order");
        // Each ID came from a different processor, so pinning the thread worked.
        assert!(m.iter().all(|a| m.iter().filter(|b| b.apic == a.apic).count() == 1), "{m:?}");
        assert!(m.iter().all(|l| describe(l.apic, m).is_some()));
    }
}
