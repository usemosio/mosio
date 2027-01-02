//! A copy of this process that has all of its threads (Linux on x86-64, with glibc).
//!
//! `fork()` copies the memory and only the thread that calls it. ANGLE and SwiftShader have threads of their own, so a page
//! with WebGL was lost in a copy: its driver waited for threads that were not there. But when they have nothing to do those
//! threads are nothing more than their stacks, which are memory and are copied, and the registers each of them sleeps with.
//! So every thread is stopped first by a signal, whose handler (`park`) leaves the registers on the stack, and in the copy
//! a new thread is started for each that goes on from there, on the same stack and with the same thread-local memory. To
//! the driver nothing has happened. What the system keeps for a thread is given to the new one: its number, where the C
//! library looks for it, and its list of robust locks.
//!
//! A process is copied only while all its other threads wait in `futex`, which is where a thread without work is. So none
//! is in the middle of something, holds the lock of the allocator, or reads from a pipe. Where that does not come about
//! soon, where a thread cannot be stopped, and on other systems there is no copy, and a worker opens the page itself. The
//! copy says that it is there only when its driver has drawn something (`works`); one that does not is ended.

/// What came of `copy`: this is still the process that asked, and its copy has that number; this is the copy; there is none.
#[cfg_attr(not(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")), expect(dead_code, reason = "no copies here"))]
pub(crate) enum Copy { Made(i32), Here, None }

#[cfg(not(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")))]
pub(crate) fn copy(_works: impl Fn() -> bool) -> Copy { Copy::None }
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
pub(crate) use linux::copy;

/// V8 marks its memory MADV_DONTFORK, so a copy of this process would not have the heap: turns that off for every mapping.
/// (MADV_DONTFORK is Linux's alone)
pub(crate) fn whole() {
    #[cfg(target_os = "linux")]
    for l in std::fs::read_to_string("/proc/self/maps").unwrap().lines() {
        let (x, y) = l.split(' ').next().unwrap().split_once('-').unwrap();
        let (x, y) = (usize::from_str_radix(x, 16).unwrap(), usize::from_str_radix(y, 16).unwrap());
        // SAFETY: changes only what a fork copies
        unsafe { libc::madvise(x as *mut libc::c_void, y - x, libc::MADV_DOFORK) };
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
mod linux {
    use super::Copy;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering::SeqCst};
    use std::time::{Duration, Instant};

    /// A thread that is stopped. `tid` is 0 where there is none.
    struct Slot {
        tid: AtomicI32,
        /// its stack pointer, above which the registers are
        sp: AtomicU64,
        /// 1 once `sp` is there
        parked: AtomicU32,
        /// whether the signal found it waiting in `futex`
        idle: AtomicU32,
        /// its thread-local memory (the register fs), and how far into that the C library keeps the thread's number
        tls: AtomicU64,
        tid_at: AtomicUsize,
        /// its list of robust locks
        robust: AtomicU64,
        /// 1 once it goes on
        gone: AtomicU32,
    }
    /// More threads than this are not copied. (SwiftShader has at most 16 that draw.)
    const MOST: usize = 64;
    static SLOTS: [Slot; MOST] = [const { Slot { tid: AtomicI32::new(0), sp: AtomicU64::new(0), parked: AtomicU32::new(0), idle: AtomicU32::new(0), tls: AtomicU64::new(0), tid_at: AtomicUsize::new(0), robust: AtomicU64::new(0), gone: AtomicU32::new(0) } }; MOST];
    /// How many times the threads are given the time `works` waits (five seconds with a driver).
    const WAITS: u32 = 12;
    /// 1 when the stopped threads are to go on.
    static GO: AtomicU32 = AtomicU32::new(0);

    unsafe extern "C" {
        /// Puts the registers a function has to keep on the stack, the stack pointer into `sp`, 1 into `parked`, and waits
        /// until `go` is not 0. Gives 0, and 1 to the thread of a copy that `mnext_revive` starts.
        fn mnext_park(sp: *const AtomicU64, parked: *const AtomicU32, go: *const AtomicU32) -> u64;
        /// Starts a thread that returns from `mnext_park` with the stack pointer `sp`. Gives its number, or an error below 0.
        fn mnext_revive(flags: u64, sp: u64, tid: u64, tid_when_gone: u64, tls: u64) -> i64;
    }
    std::arch::global_asm!(
        ".text", ".p2align 4", ".globl mnext_park", ".hidden mnext_park", ".type mnext_park, @function", "mnext_park:",
        "push rbp", "push rbx", "push r12", "push r13", "push r14", "push r15",
        "mov rbx, rdx",
        "mov [rdi], rsp",
        "mov eax, 1", "xchg [rsi], eax",
        "2:", "mov eax, [rbx]", "test eax, eax", "jnz 3f",
        // futex(go, FUTEX_WAIT_PRIVATE, 0, no end)
        "mov eax, 202", "mov rdi, rbx", "mov esi, 128", "xor edx, edx", "xor r10d, r10d", "syscall", "jmp 2b",
        "3:", "xor eax, eax", "jmp 4f",
        ".globl mnext_revive", ".hidden mnext_revive", ".type mnext_revive, @function", "mnext_revive:",
        // clone(flags, stack, parent_tid, child_tid, tls)
        "mov r10, rcx", "mov eax, 56", "syscall", "test rax, rax", "jz 5f", "ret",
        "5:", "mov eax, 1",
        "4:", "pop r15", "pop r14", "pop r13", "pop r12", "pop rbx", "pop rbp", "ret",
    );

    /// The thread-local memory of this thread.
    fn tls() -> u64 {
        let p: u64;
        // SAFETY: on x86-64 the first word there is its own address
        unsafe { std::arch::asm!("mov {}, fs:[0]", out(reg) p, options(nostack, readonly, preserves_flags)) };
        p
    }
    /// How far into its own memory the C library keeps the number of this thread (`struct pthread`); 0 when not found.
    fn tid_at(tid: i32) -> usize {
        // SAFETY: that structure is over 2,000 bytes long
        (16..1024).step_by(4).find(|at| unsafe { std::ptr::read_volatile((tls() as usize + at) as *const i32) } == tid).unwrap_or(0)
    }
    fn robust() -> u64 {
        let (mut head, mut len) = (0u64, 0usize);
        // SAFETY: two places for the answer
        unsafe { libc::syscall(libc::SYS_get_robust_list, 0, &mut head, &mut len) };
        head
    }
    /// Tells the system about the locks of a thread it does not know yet, and the C library that nobody writes the number
    /// of the processor there for it (`rseq`): it asks for it then.
    fn introduce(robust: u64, tls: u64) {
        // SAFETY: the list is the one this thread had, of the C library's length; the area lies in this thread's memory
        unsafe {
            libc::syscall(libc::SYS_set_robust_list, robust, 24usize);
            let at = RSEQ.load(SeqCst);
            if at != 0 { std::ptr::write_volatile((tls as i64 + at as i64 + 4) as *mut i32, -2); }
        }
    }
    /// Where a thread has its `rseq` area, from `tls` on; 0 where the C library has none.
    static RSEQ: AtomicI32 = AtomicI32::new(0);

    /// The signal's handler: it only makes system calls and writes to memory that is there.
    extern "C" fn park(_: i32, _: *mut libc::siginfo_t, context: *mut libc::c_void) {
        // SAFETY: errno is this thread's
        let errno = unsafe { *libc::__errno_location() };
        // SAFETY: takes nothing
        let tid = unsafe { libc::syscall(libc::SYS_gettid) } as i32;
        if let Some(s) = SLOTS.iter().find(|s| s.tid.load(SeqCst) == tid) {
            // SAFETY: the system gives the handler what the thread was doing; the instruction it goes on with can be read
            let waits = unsafe {
                let r = &(*(context as *const libc::ucontext_t)).uc_mcontext.gregs;
                // the system call is made again: `syscall`, and its number is back in rax
                r[libc::REG_RAX as usize] == libc::SYS_futex && std::ptr::read_unaligned(r[libc::REG_RIP as usize] as *const u16) == 0x050f
            };
            s.idle.store(waits as u32, SeqCst);
            s.tls.store(tls(), SeqCst);
            s.tid_at.store(tid_at(tid), SeqCst);
            s.robust.store(robust(), SeqCst);
            // SAFETY: see there
            if unsafe { mnext_park(&s.sp, &s.parked, &GO) } == 1 { introduce(s.robust.load(SeqCst), tls()); }
            s.gone.store(1, SeqCst);
        }
        // SAFETY: as above
        unsafe { *libc::__errno_location() = errno };
    }

    fn short() { std::thread::sleep(Duration::from_micros(20)); }
    /// The threads of this process but this one.
    fn others(me: i32) -> Option<Vec<i32>> {
        let mut all: Vec<i32> = std::fs::read_dir("/proc/self/task").ok()?.filter_map(|t| t.ok()?.file_name().to_str()?.parse().ok()).filter(|t| *t != me).collect();
        all.sort();
        Some(all)
    }
    fn stopped(n: usize, which: fn(&Slot) -> &AtomicU32, until: Instant) -> bool {
        while !SLOTS[..n].iter().all(|s| which(s).load(SeqCst) == 1) {
            if Instant::now() > until { return false; }
            short();
        }
        true
    }
    // SAFETY: wakes who waits there
    fn wake() { unsafe { libc::syscall(libc::SYS_futex, &GO, libc::FUTEX_WAKE | libc::FUTEX_PRIVATE_FLAG, i32::MAX) }; }
    /// Set when a thread could not be stopped.
    static NEVER: AtomicBool = AtomicBool::new(false);
    /// Lets the stopped threads go on. Nothing that waits for a lock of theirs may come before this.
    fn release(n: usize) {
        GO.store(1, SeqCst);
        wake();
        for s in &SLOTS[..n] { while s.gone.load(SeqCst) == 0 { short(); } s.tid.store(0, SeqCst); }
        GO.store(0, SeqCst);
    }
    /// Stops all other threads, each of them waiting for work. Their number.
    fn stop(me: i32, tls: u64) -> Option<usize> {
        let signal = libc::SIGRTMAX() - 3;
        static HANDLER: std::sync::Once = std::sync::Once::new();
        HANDLER.call_once(|| {
            // SAFETY: the handler is made for this; a system call it interrupts is made again. The name is the C library's
            unsafe {
                let mut a: libc::sigaction = std::mem::zeroed();
                a.sa_sigaction = park as *const () as usize;
                a.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
                libc::sigaction(signal, &a, std::ptr::null_mut());
                let at = libc::dlsym(libc::RTLD_DEFAULT, c"__rseq_offset".as_ptr()) as *const isize;
                if !at.is_null() { RSEQ.store(*at as i32, SeqCst); }
            }
        });
        // (threads look for work a little longer before they sleep)
        let until = Instant::now() + Duration::from_millis(500);
        while Instant::now() < until {
            let all = others(me)?;
            if all.len() > MOST { return None; }
            for (s, tid) in SLOTS.iter().zip(&all) {
                for w in [&s.parked, &s.gone, &s.idle] { w.store(0, SeqCst); }
                s.tid.store(*tid, SeqCst);
            }
            // from here to where all are known to wait nothing may be allocated: one of them can have the allocator's lock
            for (s, tid) in SLOTS.iter().zip(&all) {
                // SAFETY: a signal this process has a handler for, to its own threads
                if unsafe { libc::syscall(libc::SYS_tgkill, std::process::id(), *tid, signal) } != 0 { for w in [&s.parked, &s.gone] { w.store(1, SeqCst); } }
            }
            if !stopped(all.len(), |s| &s.parked, Instant::now() + Duration::from_secs(1)) {
                // one does not hear the signal, or only later: then it is not to wait for anything either
                NEVER.store(true, SeqCst);
                GO.store(1, SeqCst);
                wake();
                return None;
            }
            let at = tid_at(me);
            let known = at != 0 && SLOTS[..all.len()].iter().all(|s| s.tid_at.load(SeqCst) == at && s.tls.load(SeqCst) != tls);
            let waiting = SLOTS[..all.len()].iter().all(|s| s.idle.load(SeqCst) == 1);
            if waiting && known && others(me)? == all { return Some(all.len()); }
            release(all.len());
            if !known { return None; }
            std::thread::sleep(Duration::from_micros(300));
        }
        None
    }

    /// Copies this process with its threads. `works` waits until they have done what they were given, and says whether they
    /// have. It is asked before, since a page that is only gone through can have left them seconds of work, and in the copy.
    pub(crate) fn copy(works: impl Fn() -> bool) -> Copy {
        // SAFETY: takes nothing
        let (me, parent) = (unsafe { libc::syscall(libc::SYS_gettid) } as i32, std::process::id());
        if NEVER.load(SeqCst) || !(0..WAITS).any(|_| works()) { return Copy::None; }
        let tls = tls();
        // where the copy says that it works
        // SAFETY: a fresh mapping of a page of zeros
        let word = unsafe { libc::mmap(std::ptr::null_mut(), 4096, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED | libc::MAP_ANONYMOUS, -1, 0) };
        if word == libc::MAP_FAILED { return Copy::None; }
        // SAFETY: zeros are a good number, and the mapping is there until it is taken away below
        let there = unsafe { &*(word as *const AtomicU32) };
        // SAFETY: nobody looks at it any more where this is called
        let gone = || unsafe { libc::munmap(word, 4096) };
        super::whole();
        let Some(n) = stop(me, tls) else { gone(); return Copy::None };
        let (at, robust) = (tls + tid_at(me) as u64, robust());
        // What the C library's fork() does besides is for a process whose other threads are gone.
        // SAFETY: as that one calls it: the copy's number is written where this thread has its own
        let pid = unsafe { libc::syscall(libc::SYS_clone, (libc::SIGCHLD | libc::CLONE_CHILD_SETTID | libc::CLONE_CHILD_CLEARTID) as usize, 0usize, 0usize, at, 0usize) } as i32;
        if pid == 0 {
            // SAFETY: as in the thread of the process this is a copy of
            unsafe { libc::syscall(libc::SYS_set_robust_list, robust, 24usize) };
            if !crate::stop::tie(parent, libc::SIGKILL) { ended() }
            if own_file().is_none() { ended() }
            let flags = libc::CLONE_VM | libc::CLONE_FS | libc::CLONE_FILES | libc::CLONE_SIGHAND | libc::CLONE_THREAD | libc::CLONE_SYSVSEM | libc::CLONE_SETTLS | libc::CLONE_PARENT_SETTID | libc::CLONE_CHILD_CLEARTID;
            for s in &SLOTS[..n] {
                let (tls, at) = (s.tls.load(SeqCst), s.tls.load(SeqCst) + s.tid_at.load(SeqCst) as u64);
                // SAFETY: the stack and the memory of a thread that waits in `mnext_park`, and that this process has not
                if unsafe { mnext_revive(flags as u64, s.sp.load(SeqCst), at, at, tls) } < 0 { ended() }
            }
            if !stopped(n, |s| &s.gone, Instant::now() + Duration::from_secs(5)) { ended() }
            for s in &SLOTS[..n] { s.tid.store(0, SeqCst); }
            if !works() { ended() }
            there.store(1, SeqCst);
            return Copy::Here;
        }
        release(n);
        let until = Instant::now() + Duration::from_secs(10);
        let mut made = pid > 0;
        while made && there.load(SeqCst) == 0 {
            // SAFETY: a child of this process that nothing else waits for
            if unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) } != 0 { made = false; }
            // SAFETY: as above
            else if Instant::now() > until { unsafe { libc::kill(pid, libc::SIGKILL); libc::waitpid(pid, std::ptr::null_mut(), 0) }; made = false; }
            else { short(); }
        }
        gone();
        if made { Copy::Made(pid) } else { Copy::None }
    }
    /// The code SwiftShader makes of shaders lies in private mappings of one nameless file, which it makes as long as the
    /// longest. Two processes that go on with the same file each remember a length of their own, and one that makes it
    /// shorter takes pages of code from the other. So a copy gets a file of its own under the same number, as long as that
    /// one is. (The code that is there stays in the first, which only the process it is from makes longer.)
    fn own_file() -> Option<()> {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        for f in std::fs::read_dir("/proc/self/fd").ok()?.flatten() {
            if !std::fs::read_link(f.path()).is_ok_and(|to| to.to_string_lossy().starts_with("/memfd:swiftshader_jit")) { continue; }
            let fd: i32 = f.file_name().to_str()?.parse().ok()?;
            let len = std::fs::metadata(f.path()).ok()?.len();
            // SAFETY: a name, and two descriptors that are open; the new one is owned here until it has its place
            unsafe {
                let new = libc::memfd_create(c"swiftshader_jit".as_ptr(), 0);
                if new < 0 { return None; }
                let new = std::fs::File::from(OwnedFd::from_raw_fd(new));
                new.set_len(len).ok()?;
                if libc::dup2(new.as_raw_fd(), fd) != fd { return None; }
            }
        }
        Some(())
    }
    /// Ends a copy that is no use.
    fn ended() -> ! {
        // SAFETY: ends the process and runs nothing of it
        unsafe { libc::_exit(1) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::mpsc::channel;

        /// (in a process of its own: other tests have threads that come and go)
        #[test]
        fn a_copy_has_the_threads() {
            if std::env::var_os("MNEXT_TEST_COPY").is_none() {
                let run = std::process::Command::new(std::env::current_exe().unwrap()).args(["--test-threads=1", "a_copy_has_the_threads"]).env("MNEXT_TEST_COPY", "1").output().unwrap();
                assert!(run.status.success(), "{run:?}");
                return;
            }
            // threads that double what they are sent, each with something of its own in thread-local memory
            thread_local! { static MINE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
            let all: Vec<_> = (1..=5u64).map(|k| {
                let ((to, inbox), (outbox, from)) = (channel::<u64>(), channel::<u64>());
                std::thread::spawn(move || { MINE.set(k); for v in inbox { let s = format!("{}", v * 2 + MINE.get()); let _ = outbox.send(s.parse().unwrap()); } });
                (to, from)
            }).collect();
            let works = || all.iter().zip(1..).all(|((to, from), k)| (0..50).all(|v| { to.send(v).unwrap(); from.recv_timeout(Duration::from_secs(5)) == Ok(v * 2 + k) }));
            assert!(works());
            for _ in 0..20 {
                match copy(works) {
                    Copy::Here => {
                        // a copy of a copy
                        let again = copy(works);
                        if matches!(again, Copy::Here) { unsafe { libc::_exit(7) } }
                        let Copy::Made(pid) = again else { ended() };
                        let mut code = 0;
                        unsafe { libc::waitpid(pid, &mut code, 0) };
                        unsafe { libc::_exit(if libc::WEXITSTATUS(code) == 7 && works() { 9 } else { 1 }) }
                    }
                    Copy::Made(pid) => {
                        let mut code = 0;
                        unsafe { libc::waitpid(pid, &mut code, 0) };
                        assert_eq!(libc::WEXITSTATUS(code), 9);
                        assert!(works());
                    }
                    Copy::None => panic!("no copy"),
                }
            }
        }
    }
}
