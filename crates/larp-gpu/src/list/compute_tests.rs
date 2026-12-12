//! Title compute lists recorded, cut, closed and run on a compute queue of
//! the card's (`crate::queues::async_compute`). They need a D3D12 device and
//! the switch, which is read once a process:
//!
//! `LARP_ASYNC_COMPUTE=1 cargo test -p larp-gpu --lib compute_tests -- --ignored`
//! (and again with `LARP_DEFER_LISTS=1`, the calls written down first).

use std::mem::transmute;
use std::ptr::null;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::*;

const DIRECT_KIND: u32 = 0;
const COMPUTE_KIND: u32 = 2;
/// `D3D12_COMPARISON_FUNC_EQUAL`.
const EQUAL: u32 = 3;
const TIMEOUT: Duration = Duration::from_secs(10);

/// A title object of ours, released at the end.
struct Guest(This);

impl Guest {
    fn slot(&self, index: usize) -> *const () {
        // SAFETY: a live object; the test names slots of its table.
        unsafe { *(*self.0).table().add(index) }
    }

    /// A list method by its slot in older titles' lists.
    fn method(&self, older: usize) -> *const () {
        self.slot(if crate::device::newer() { newer_slot(older) } else { older })
    }

    fn write64(&self, word: &'static AtomicU64, value: u64) {
        // SAFETY: the slot's signature.
        let f: extern "system" fn(This, u64, u64, u32, u32) = unsafe { transmute(self.method(70)) };
        f(self.0, word.as_ptr() as u64, value, 0, 0);
    }

    fn wait64(&self, word: &'static AtomicU64, value: u64) {
        // SAFETY: the slot's signature.
        let f: extern "system" fn(This, u64, u32, u64) = unsafe { transmute(self.method(72)) };
        f(self.0, word.as_ptr() as u64, EQUAL, value);
    }

    fn close(&self) {
        // SAFETY: the slot's signature.
        let f: extern "system" fn(This) -> HRESULT = unsafe { transmute(self.method(9)) };
        assert_eq!(f(self.0), S_OK);
    }

    fn reset(&self, allocator: &Guest) {
        // SAFETY: the slot's signature.
        let f: extern "system" fn(This, This, This) -> HRESULT = unsafe { transmute(self.method(10)) };
        assert_eq!(f(self.0, allocator.0, null()), S_OK);
    }

    /// Of a queue: runs `list`.
    fn run(&self, list: &Guest) {
        // SAFETY: the slot's signature.
        let f: extern "system" fn(This, u32, *const This) = unsafe { transmute(self.slot(10)) };
        f(self.0, 1, &list.0);
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        // SAFETY: the slot's signature; the test's one reference.
        let release: extern "system" fn(This) -> u32 = unsafe { transmute(self.slot(2)) };
        release(self.0);
    }
}

/// A title queue of `kind` (the console's description: type, flags, engine
/// or pipe, queue).
fn queue(kind: u32) -> Guest {
    let desc = [kind, 0u32, 0, 0];
    let mut out = null();
    let made = crate::queue::create_x(null(), desc.as_ptr().cast(), &PAGEABLE_IIDS[0], &mut out);
    assert_eq!(made, S_OK);
    Guest(out)
}

/// A title list of `kind`, open, and its allocator.
fn list(kind: u32) -> (Guest, Guest) {
    let mut allocator = null();
    assert_eq!(create_allocator(null(), kind, &ALLOCATOR_IIDS[0], &mut allocator), S_OK);
    let allocator = Guest(allocator);
    let mut out = null();
    assert_eq!(new_list(kind, allocator.0, null(), &LIST_IIDS[0], &mut out), S_OK);
    (allocator, Guest(out))
}

/// Waits until `word` holds `value`, running what the queues hold.
fn until(word: &AtomicU64, value: u64, what: &str) {
    let end = Instant::now() + TIMEOUT;
    while word.load(Ordering::Acquire) != value {
        crate::queue::release_held(false, crate::queue::Releaser::Queue);
        assert!(Instant::now() < end, "{what}: {} instead of {value} after {TIMEOUT:?}", word.load(Ordering::Acquire));
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// What a test records now, for [`says_failures`].
static NOW: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// A failure of the host's (a list that does not close) ends the process:
/// with its text and what was recorded, here.
fn says_failures() {
    crate::host::on_failure(|text| {
        eprintln!("{text}\nrecording: {}", NOW.lock().unwrap_or_else(|e| e.into_inner()));
        std::process::exit(101)
    });
}

fn device_is_there(host: &crate::host::Host, what: &str) {
    // SAFETY: a plain query.
    let reason = unsafe { host.device.GetDeviceRemovedReason() };
    assert!(reason.is_ok(), "{what}: the device is gone: {reason:?}");
}

/// The loading crash of amd-4.6.1-test.22: the title's async compute lists
/// wait for a value another queue writes, so larp cuts them there and sets
/// the title's state again on the next host list. That set the render
/// targets, which a compute list refuses: it did not close, and the run
/// ended.
#[test]
#[ignore = "needs a D3D12 device and LARP_ASYNC_COMPUTE=1"]
fn a_compute_list_cut_at_a_wait_and_at_a_write_runs() {
    says_failures();
    let host = crate::host::host().expect("a D3D12 device");
    assert!(crate::queues::async_compute(), "run with LARP_ASYNC_COMPUTE=1");
    static READY: AtomicU64 = AtomicU64::new(0);
    static ANSWER: AtomicU64 = AtomicU64::new(0);
    static BEGUN: AtomicU64 = AtomicU64::new(0);
    static DONE: AtomicU64 = AtomicU64::new(0);

    let (graphics, compute) = (queue(DIRECT_KIND), queue(COMPUTE_KIND));
    let (ga, gl) = list(DIRECT_KIND);
    let (ca, cl) = list(COMPUTE_KIND);
    for frame in 1..=40u64 {
        if frame > 1 {
            gl.reset(&ga);
            cl.reset(&ca);
        }
        // The compute list: some work, a wait for the graphics queue's
        // value (a cut), work, a value the graphics queue waits for (the
        // list ends at it), work.
        cl.write64(&BEGUN, frame);
        cl.wait64(&READY, frame);
        crate::list::with_state(cl.0, |host, _| {
            assert!(host.compute, "a compute list's part after a wait is a compute list");
        });
        cl.write64(&BEGUN, 1000 + frame);
        cl.write64(&ANSWER, frame);
        cl.write64(&DONE, frame);
        cl.close();
        // The graphics list: gives the value, then waits for the answer.
        gl.write64(&READY, frame);
        gl.wait64(&ANSWER, frame);
        gl.write64(&BEGUN, 2000 + frame);
        gl.close();
        compute.run(&cl);
        graphics.run(&gl);
        until(&DONE, frame, "the compute list's last write");
        until(&BEGUN, 2000 + frame, "the graphics list's write after the answer");
        device_is_there(host, "after a frame");
    }
}

/// Runs closed `list` on a compute queue of the test's own.
fn runs_on_a_compute_queue(host: &crate::host::Host, list: &crate::host::HostList) {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    use windows::core::Interface;
    // SAFETY: plain objects of the test's own; the closed list and what it
    // names live through the wait.
    unsafe {
        let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COMPUTE, ..Default::default() };
        let queue: ID3D12CommandQueue = host.device.CreateCommandQueue(&desc).expect("a compute queue");
        let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence");
        let event = CreateEventW(None, false, false, None).expect("an event");
        queue.ExecuteCommandLists(&[Some(list.list.cast().expect("a command list"))]);
        queue.Signal(&fence, 1).expect("a signal");
        fence.SetEventOnCompletion(1, event).expect("an event on the fence");
        let waited = WaitForSingleObject(event, 10_000);
        CloseHandle(event).expect("the event closed");
        device_is_there(host, "after the layer's own work");
        assert_eq!(waited, WAIT_OBJECT_0, "the list did not run in 10 s");
    }
}

/// What the layer records of its own into the title's lists: its waits, the
/// copies between depth textures and their twins, the clamp of indirect
/// dispatches, ray tracing's barriers, the title's state set again. None of
/// it may keep a compute list from closing.
#[test]
#[ignore = "needs a D3D12 device and LARP_ASYNC_COMPUTE=1"]
fn the_layers_own_work_runs_on_a_compute_list() {
    use crate::barriers::{Global, WHOLE, Wait, record_global, wait, wait_buffers};
    use crate::hostmem::Pool;
    says_failures();
    let host = crate::host::host().expect("a D3D12 device");
    assert!(crate::queues::async_compute(), "run with LARP_ASYNC_COMPUTE=1");
    let list = || {
        let list = host.new_list_of_kind(true, COMPUTE_KIND).expect("a host list");
        assert!(list.compute);
        list
    };

    let waits = list();
    let buffer = host.uav_buffer(Pool::Bind, 4096).expect("a buffer");
    for w in [Wait::ClampAfter, Wait::WindowVisibility, Wait::CopyBefore, Wait::CopyBetween, Wait::CopyAfter] {
        wait(&waits, w);
        wait_buffers(&waits, w, &[&buffer]);
    }
    waits.close();
    runs_on_a_compute_queue(host, &waits);

    // R32 (one plane), R24G8 and R32G8X24 typeless (a stencil plane too,
    // whose depth plane only a draw gives back: left out).
    for format in [39, 44, 19] {
        let twins = list();
        let (depth, twin) = crate::resource::depth_and_twin_for_test(format).expect("a depth texture and its twin");
        twins.twin_in(&depth, &twin, WHOLE);
        twins.twin_out(&depth, &twin, WHOLE);
        twins.close();
        runs_on_a_compute_queue(host, &twins);
    }

    let clamp = list();
    let (arguments, data) = host.shared_buffer(Pool::Bind, 256).expect("a mapped buffer");
    // SAFETY: the buffer's own mapping.
    unsafe { data.cast::<[u32; 3]>().write([100, 1, 1]) };
    crate::indirect::bound_split(&clamp, (&arguments, 0)).expect("a clamp recorded");
    clamp.close();
    runs_on_a_compute_queue(host, &clamp);

    // `crate::rt`: around the builds, and around the copies of structures.
    let rays = list();
    let (all_shading, build, copy_as, copy, compute, pixel) = (0x1000, 0x80_0000, 0x100_0000, 0x200, 0x80, 0x10);
    let (unordered, read, copied, as_read, as_write) = (0x10, 0x80, 0x400, 0x4000, 0x8000);
    record_global(
        &rays.list7,
        Global {
            sync: [all_shading | build | copy_as | copy, compute | build],
            access: [unordered | as_write | copied | read, read | unordered | as_read | as_write],
        },
    );
    record_global(
        &rays.list7,
        Global {
            sync: [build | copy_as | compute | pixel, copy_as | compute],
            access: [as_write | unordered | read, as_read | as_write | unordered],
        },
    );
    rays.close();
    runs_on_a_compute_queue(host, &rays);

    // The title's state set again after work that is not ours, with all the
    // graphics state there is set before.
    let (_allocator, title) = super::compute_tests::list(COMPUTE_KIND);
    with_state(title.0, |host_list, state| {
        assert!(host_list.compute);
        state.after_foreign(host_list);
        state.replay(host_list);
    });
    title.close();
    crate::list::with_state(title.0, |host_list, _| runs_on_a_compute_queue(host, host_list));
}

/// Every barrier side a list of either queue takes closes on a compute list
/// as the layer records it: each layout with each access it holds there or
/// on the graphics queue, against a side that takes any.
#[test]
#[ignore = "needs a D3D12 device and LARP_ASYNC_COMPUTE=1"]
fn every_texture_side_closes_on_a_compute_list() {
    says_failures();
    let host = crate::host::host().expect("a D3D12 device");
    assert!(crate::queues::async_compute(), "run with LARP_ASYNC_COMPUTE=1");
    let (depth, twin) = crate::resource::depth_and_twin_for_test(39).expect("a depth texture and its twin");
    let textures = [&depth.texture, &twin.colour.texture];
    // Accesses each layout holds (the specification's table), and syncs that
    // go with each access.
    const LAYOUTS: [(u32, &[u32]); 18] = [
        (0, &[0, 0x80, 0x400, 0x800, 0x880]),
        (1, &[0, 0x80, 0x800, 0x880]),
        (2, &[0]),
        (3, &[0]),
        (4, &[0]),
        (5, &[0]),
        (6, &[0, 0x80]),
        (7, &[0, 0x800]),
        (8, &[0, 0x400]),
        (9, &[0]),
        (10, &[0]),
        (18, &[0, 0x80, 0x400, 0x800]),
        (19, &[0, 0x80, 0x800, 0x880]),
        (20, &[0]),
        (21, &[0, 0x80]),
        (22, &[0, 0x800]),
        (23, &[0, 0x400]),
        (24, &[0, 0x80, 0x400, 0x800]),
    ];
    let mut tried = 0;
    for texture in textures {
        for (layout, accesses) in LAYOUTS {
            for &access in accesses {
                for sync in [0x1u32, 0x10, 0x80, 0x200, 0x1000, 0x1000 | 0x200, 0x10 | 0x80] {
                    // Each access has its sync and each sync an access, or
                    // D3D12 refuses the side on every queue.
                    let (shading, copy) = (sync & 0x1090 != 0, sync & 0x200 != 0);
                    let goes = sync == 1 || access == 0 || (access & 0x80 != 0) == shading && (access & 0xC00 != 0) == copy;
                    if !goes {
                        continue;
                    }
                    for after in [false, true] {
                        let list = host.new_list_of_kind(true, COMPUTE_KIND).expect("a host list");
                        let (side, free) = ((sync, access, layout), (1, 0, 0));
                        let (b, a) = if after { (free, side) } else { (side, free) };
                        *NOW.lock().unwrap() = format!("sync {sync:#x} access {access:#x} layout {layout} after {after}");
                        crate::barriers::record_side_for_test(&list, texture, [b.0, a.0], [b.1, a.1], [b.2, a.2]);
                        // Ends the test with the failure's text if refused.
                        list.close();
                        tried += 1;
                    }
                }
            }
        }
    }
    assert!(tried > 300, "{tried} sides");
}

/// What a compute list writes into a title buffer (a copy in the card's
/// memory, from 1 MiB on) is found by the compare behind the submission's
/// lists, on the compute queue too, and comes back to title memory; another
/// range of the buffer goes to the list's constants on the card.
#[test]
#[ignore = "needs a D3D12 device and LARP_ASYNC_COMPUTE=1"]
fn what_a_compute_list_writes_comes_back_to_title_memory() {
    use crate::askwhy::{Ask, Who};
    use crate::barriers::{Wait, wait};
    use crate::hostmem::Pool;
    says_failures();
    let host = crate::host::host().expect("a D3D12 device");
    assert!(crate::queues::async_compute(), "run with LARP_ASYNC_COMPUTE=1");
    const SIZE: usize = 2 << 20;
    const LEN: usize = 4096;
    /// Where the lists write, and what they read as constants.
    const WRITTEN: usize = 3 << 16;
    const READ: usize = 1 << 20;
    static DONE: AtomicU64 = AtomicU64::new(0);

    // Title memory, on 64 KiB (never freed: the layer knows it to the end).
    let memory = Box::leak(vec![0u8; SIZE + (1 << 16)].into_boxed_slice());
    let start = (memory.as_mut_ptr() as usize).next_multiple_of(1 << 16);
    crate::shadow::register(1, start as u64, SIZE as u64);
    let shadow = crate::shadow::find(start as u64, SIZE as u64).expect("the buffer's host copy");
    assert!(shadow.carded(), "a copy of 2 MiB is in the card's memory");
    let (source, data) = host.shared_buffer(Pool::Bind, LEN as u64).expect("a mapped buffer");

    let compute = queue(COMPUTE_KIND);
    let (ca, cl) = list(COMPUTE_KIND);
    for frame in 1..=30u64 {
        if frame > 1 {
            cl.reset(&ca);
        }
        // SAFETY: the buffer's own mapping; no list that reads it is running
        // (each is waited for below).
        unsafe { data.write_bytes(frame as u8, LEN) };
        with_state(cl.0, |host_list, _| {
            let ask = || Ask::sized(Who::Vertex, LEN as u64);
            shadow.refresh(host_list, (start + WRITTEN) as u64, LEN as u64, ask());
            shadow.refresh(host_list, (start + READ) as u64, 256, ask());
            host_list.card_constants(&shadow, (start + READ) as u64, 256).expect("constants on the card");
            // SAFETY: an open list; live buffers, the ranges inside them.
            unsafe { host_list.list.CopyBufferRegion(&shadow.buffer, WRITTEN as u64, &source, 0, LEN as u64) };
            shadow.gpu_writes(host_list, (start + WRITTEN) as u64, LEN as u64);
            wait(host_list, Wait::CopyAfter);
        });
        cl.write64(&DONE, frame);
        cl.close();
        compute.run(&cl);
        until(&DONE, frame, "the compute list's last write");
        let end = Instant::now() + TIMEOUT;
        loop {
            // SAFETY: the test's own memory, which the layer's threads write
            // byte by byte; read volatile.
            let at = |i: usize| unsafe { ((start + WRITTEN + i) as *const u8).read_volatile() };
            if at(0) == frame as u8 && at(LEN - 1) == frame as u8 {
                break;
            }
            assert!(Instant::now() < end, "frame {frame}: title memory holds {} and {}", at(0), at(LEN - 1));
            std::thread::sleep(Duration::from_millis(1));
        }
        device_is_there(host, "after a frame");
    }
}
