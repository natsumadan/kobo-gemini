use anyhow::{Context, Result};
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::unix::io::AsRawFd;
use std::time::{Duration, SystemTime};

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;
const EV_SW: u16 = 0x05;

const SYN_REPORT: u16 = 0x00;
const BTN_TOUCH: u16 = 0x14a;
const KEY_POWER: u16 = 116;
const SW_LID: u16 = 0x00;

const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;

// EVIOCGRAB = _IOW('E', 0x90, int)
const EVIOCGRAB: u32 = 0x4004_4590;

// EVIOCGABS(abs) = _IOR('E', 0x40 + abs, struct input_absinfo) where input_absinfo is 24 bytes
fn eviocgabs(abs: u16) -> u32 {
    0x8018_4540 + abs as u32
}

#[repr(C)]
#[derive(Default)]
struct InputAbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct KernelInputEvent32 {
    tv_sec: u32,
    tv_usec: u32,
    type_: u16,
    code: u16,
    value: i32,
}

#[derive(Debug, Clone, Copy)]
pub enum TouchEvent {
    Tap { x: i32, y: i32 },
    SwipeVertical { start_y: i32, end_x: i32, end_y: i32, dy: i32 },
    SleepRequested,
    WakeRedraw,
}

enum DeviceKind {
    Touch,
    PowerKeys,
}

struct InputDeviceState {
    file: File,
    kind: DeviceKind,
    max_x: i32,
    max_y: i32,
    swap_xy: bool,
    invert_x: bool,
    invert_y: bool,
    cur_x: i32,
    cur_y: i32,
    raw_x: i32,
    raw_y: i32,
    start_x: Option<i32>,
    start_y: Option<i32>,
    touching: bool,
    saw_down: bool,
    saw_up: bool,
}

impl InputDeviceState {
    fn update_scaled(&mut self, screen_w: i32, screen_h: i32) {
        let (rx, ry, mx, my) = if self.swap_xy {
            (self.raw_y, self.raw_x, self.max_y, self.max_x)
        } else {
            (self.raw_x, self.raw_y, self.max_x, self.max_y)
        };
        let sx = ((rx as i64 * screen_w as i64) / mx as i64).clamp(0, screen_w as i64 - 1) as i32;
        let sy = ((ry as i64 * screen_h as i64) / my as i64).clamp(0, screen_h as i64 - 1) as i32;
        self.cur_x = if self.invert_x { (screen_w - 1) - sx } else { sx };
        self.cur_y = if self.invert_y { (screen_h - 1) - sy } else { sy };
    }

    fn read_event(&mut self, screen_w: i32, screen_h: i32) -> Result<Option<TouchEvent>> {
        let mut buf = [0u8; std::mem::size_of::<KernelInputEvent32>()];
        self.file.read_exact(&mut buf)?;
        let ev: KernelInputEvent32 = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const _) };

        if matches!(self.kind, DeviceKind::PowerKeys) {
            if (ev.type_ == EV_KEY && ev.code == KEY_POWER && ev.value == 1)
                || (ev.type_ == EV_SW && ev.code == SW_LID && ev.value == 1)
            {
                eprintln!("Sleep/power event detected (type={}, code={})", ev.type_, ev.code);
                return Ok(Some(TouchEvent::SleepRequested));
            }
            return Ok(None);
        }

        match ev.type_ {
            EV_ABS => match ev.code {
                ABS_MT_POSITION_X | ABS_X => {
                    self.raw_x = ev.value;
                    self.update_scaled(screen_w, screen_h);
                    if !self.touching {
                        self.touching = true;
                        self.saw_down = true;
                    }
                }
                ABS_MT_POSITION_Y | ABS_Y => {
                    self.raw_y = ev.value;
                    self.update_scaled(screen_w, screen_h);
                    if !self.touching {
                        self.touching = true;
                        self.saw_down = true;
                    }
                }
                ABS_MT_TRACKING_ID => {
                    if ev.value >= 0 {
                        self.touching = true;
                        self.saw_down = true;
                    } else if self.touching {
                        self.touching = false;
                        self.saw_up = true;
                    }
                }
                _ => {}
            },
            EV_KEY if ev.code == BTN_TOUCH => {
                if ev.value == 1 {
                    self.touching = true;
                    self.saw_down = true;
                } else if ev.value == 0 && self.touching {
                    self.touching = false;
                    self.saw_up = true;
                }
            }
            EV_SYN if ev.code == SYN_REPORT => {
                if self.saw_down {
                    self.start_x = Some(self.cur_x);
                    self.start_y = Some(self.cur_y);
                    self.saw_down = false;
                }
                if self.saw_up {
                    self.saw_up = false;
                    let sx = self.start_x.take().unwrap_or(self.cur_x);
                    let sy = self.start_y.take().unwrap_or(self.cur_y);
                    let dx = (self.cur_x - sx).abs();
                    let dy = self.cur_y - sy;
                    if dy.abs() > 70 && dy.abs() > dx {
                        return Ok(Some(TouchEvent::SwipeVertical {
                            start_y: sy,
                            end_x: self.cur_x,
                            end_y: self.cur_y,
                            dy,
                        }));
                    }
                    return Ok(Some(TouchEvent::Tap {
                        x: self.cur_x,
                        y: self.cur_y,
                    }));
                }
            }
            _ => {}
        }

        Ok(None)
    }
}

pub struct TouchInput {
    devices: Vec<InputDeviceState>,
    screen_w: i32,
    screen_h: i32,
    last_wall: SystemTime,
}

impl TouchInput {
    /// Scans `/dev/input/event0..9` for touch devices (grabbed exclusively with `EVIOCGRAB`)
    /// and power/cover key devices (monitored without grabbing).
    pub fn open_auto(screen_w: i32, screen_h: i32, fb_rotate: u32) -> Result<Self> {
        let mut devices = Vec::new();

        for idx in 0..10 {
            let path = format!("/dev/input/event{}", idx);
            let Ok(file) = OpenOptions::new().read(true).open(&path) else {
                continue;
            };

            let mut abs_mt_x = InputAbsInfo::default();
            let mut abs_mt_y = InputAbsInfo::default();
            let rc_mtx = unsafe {
                libc::ioctl(file.as_raw_fd(), eviocgabs(ABS_MT_POSITION_X) as _, &mut abs_mt_x)
            };
            let rc_mty = unsafe {
                libc::ioctl(file.as_raw_fd(), eviocgabs(ABS_MT_POSITION_Y) as _, &mut abs_mt_y)
            };

            let mut max_pair = if rc_mtx >= 0
                && rc_mty >= 0
                && abs_mt_x.maximum > 0
                && abs_mt_y.maximum > 0
                && abs_mt_x.maximum < 1_000_000
                && abs_mt_y.maximum < 1_000_000
            {
                Some((abs_mt_x.maximum, abs_mt_y.maximum, "multitouch"))
            } else {
                None
            };

            if max_pair.is_none() {
                let mut abs_x = InputAbsInfo::default();
                let mut abs_y = InputAbsInfo::default();
                let rc_sx = unsafe { libc::ioctl(file.as_raw_fd(), eviocgabs(ABS_X) as _, &mut abs_x) };
                let rc_sy = unsafe { libc::ioctl(file.as_raw_fd(), eviocgabs(ABS_Y) as _, &mut abs_y) };
                if rc_sx >= 0
                    && rc_sy >= 0
                    && abs_x.maximum > 100
                    && abs_y.maximum > 100
                    && abs_x.maximum < 1_000_000
                    && abs_y.maximum < 1_000_000
                {
                    max_pair = Some((abs_x.maximum, abs_y.maximum, "single/stylus"));
                }
            }

            if let Some((max_x, max_y, kind)) = max_pair {
                let swap_xy = (max_x > max_y) != (screen_w > screen_h);
                let (invert_x, invert_y) = if swap_xy {
                    match fb_rotate {
                        1 => (false, true), // 180 deg from rotate=3
                        _ => (true, false), // rotate=3 (standard Elipsa 2E portrait)
                    }
                } else {
                    match fb_rotate {
                        2 => (true, true),
                        _ => (false, false),
                    }
                };
                let grab_rc = unsafe { libc::ioctl(file.as_raw_fd(), EVIOCGRAB as _, 1 as libc::c_int) };
                eprintln!(
                    "Opened {} ({}, max={}x{}, rotate={}, swap_xy={}, invert=({},{}), grab_rc={})",
                    path, kind, max_x, max_y, fb_rotate, swap_xy, invert_x, invert_y, grab_rc
                );
                devices.push(InputDeviceState {
                    file,
                    kind: DeviceKind::Touch,
                    max_x: max_x.max(1),
                    max_y: max_y.max(1),
                    swap_xy,
                    invert_x,
                    invert_y,
                    cur_x: 0,
                    cur_y: 0,
                    raw_x: 0,
                    raw_y: 0,
                    start_x: None,
                    start_y: None,
                    touching: false,
                    saw_down: false,
                    saw_up: false,
                });
            } else if idx <= 1 {
                // Monitor event0/event1 for power button / sleep cover without grabbing
                devices.push(InputDeviceState {
                    file,
                    kind: DeviceKind::PowerKeys,
                    max_x: 1,
                    max_y: 1,
                    swap_xy: false,
                    invert_x: false,
                    invert_y: false,
                    cur_x: 0,
                    cur_y: 0,
                    raw_x: 0,
                    raw_y: 0,
                    start_x: None,
                    start_y: None,
                    touching: false,
                    saw_down: false,
                    saw_up: false,
                });
            }
        }

        if !devices.iter().any(|d| matches!(d.kind, DeviceKind::Touch)) {
            let fallback = "/dev/input/event1";
            let file = File::open(fallback)
                .with_context(|| format!("No touch input device found (tried event0..9 and {})", fallback))?;
            let _ = unsafe { libc::ioctl(file.as_raw_fd(), EVIOCGRAB as _, 1 as libc::c_int) };
            eprintln!("Opened fallback {}", fallback);
            devices.push(InputDeviceState {
                file,
                kind: DeviceKind::Touch,
                max_x: screen_w.max(1),
                max_y: screen_h.max(1),
                swap_xy: false,
                invert_x: false,
                invert_y: false,
                cur_x: 0,
                cur_y: 0,
                raw_x: 0,
                raw_y: 0,
                start_x: None,
                start_y: None,
                touching: false,
                saw_down: false,
                saw_up: false,
            });
        }

        Ok(Self {
            devices,
            screen_w,
            screen_h,
            last_wall: SystemTime::now(),
        })
    }

    /// Blocks until a TouchEvent or sleep/wake notification occurs.
    pub fn next_event(&mut self) -> Result<TouchEvent> {
        let mut pollfds: Vec<libc::pollfd> = self
            .devices
            .iter()
            .map(|d| libc::pollfd {
                fd: d.file.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();

        loop {
            let rc = unsafe { libc::poll(pollfds.as_mut_ptr(), pollfds.len() as _, 3000) };
            let now = SystemTime::now();
            if let Ok(elapsed) = now.duration_since(self.last_wall) {
                self.last_wall = now;
                if elapsed > Duration::from_secs(6) {
                    eprintln!("Wake from suspend detected ({}s elapsed)", elapsed.as_secs());
                    return Ok(TouchEvent::WakeRedraw);
                }
            } else {
                self.last_wall = now;
            }

            if rc < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err.into());
            }
            if rc == 0 {
                continue;
            }

            for (i, pfd) in pollfds.iter_mut().enumerate() {
                if (pfd.revents & libc::POLLIN) != 0 {
                    pfd.revents = 0;
                    if let Some(ev) = self.devices[i].read_event(self.screen_w, self.screen_h)? {
                        return Ok(ev);
                    }
                }
            }
        }
    }
}
