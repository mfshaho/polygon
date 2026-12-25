use polygon_probe::{
    hid::{Model, Transport},
    profile::Profile,
    session::Session,
    stick::{Curve, Settings},
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

struct Count;
static CALLS: AtomicUsize = AtomicUsize::new(0);
// SAFETY: Pass every layout and pointer unchanged to System. Counter does not allocate.
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        CALLS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: caller supplies the GlobalAlloc contract.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        // SAFETY: allocation came from System with this layout.
        unsafe { System.dealloc(p, layout) }
    }
}
#[global_allocator]
static HEAP: Count = Count;

#[test]
fn measured_report_loop() {
    let mut session = Session::new(Profile::default().compile().unwrap());
    let g = session.generation();
    let p = Profile {
        left_stick: Settings {
            curve_type: Curve::Power,
            curve_gamma: Some(0.65),
            gains: Some([1.01; 32]),
            ..Default::default()
        },
        right_stick: Settings {
            curve_type: Curve::Custom,
            curve_points: vec![[0., 0.], [0.25, 0.09], [0.55, 0.5], [0.8, 0.94], [1., 1.]],
            inner_deadzone: 0.05,
            outer_deadzone: 0.93,
            axial_deadzone: 0.02,
            anti_deadzone: 0.03,
            gains: Some([0.97; 32]),
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(session.edit(g, 1, p.compile().unwrap()));
    let mut input = [0; 64];
    input[0] = 1;
    for model in [Model::DualSense, Model::DualShock4, Model::DualSenseEdge] {
        let mut times = vec![0u64; 100000];
        let start = Instant::now();
        let before = CALLS.load(Ordering::Relaxed);
        for (i, t) in times.iter_mut().enumerate() {
            input[1..5].copy_from_slice(&(i as u32).wrapping_mul(2654435761).to_le_bytes());
            let time = Instant::now();
            let raw = model.axes(Transport::Usb, black_box(&input)).unwrap();
            let (version, profile) = session.boundary(g).unwrap();
            let out = black_box(profile.apply(raw));
            *t = time.elapsed().as_nanos() as u64;
            assert_eq!(version, 1);
            assert!(out.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1.));
        }
        let calls = CALLS.load(Ordering::Relaxed) - before;
        let wall = start.elapsed();
        times.sort_unstable();
        println!(
            "{model:?} 100000 reports: allocations {calls}, p50 {} ns, p99 {} ns, max {} ns, loop {wall:?}",
            times[49999], times[98999], times[99999]
        );
        assert_eq!(calls, 0);
    }
}
