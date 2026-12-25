//! COM stays on this worker. Never select the system default endpoint.
use polygon_probe::{audio::Block, device::Choice, output::Status};
use std::{
    io::{self, Error},
    sync::{atomic::Ordering, mpsc::Receiver},
    time::Duration,
};
use windows::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, Properties::*},
        Media::Audio::*,
        System::Com::*,
    },
    core::{GUID, PCWSTR},
};
struct Apartment;
impl Apartment {
    fn new() -> io::Result<Self> {
        // SAFETY: balanced on the current worker before it exits.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(Error::other)?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: one successful CoInitializeEx on this thread.
        unsafe { CoUninitialize() }
    }
}
fn container(c: &Choice) -> io::Result<GUID> {
    instance_container(&c.instance)
}
fn instance_container(instance: &str) -> io::Result<GUID> {
    let wide: Vec<_> = instance.encode_utf16().chain([0]).collect();
    let mut node = 0;
    let mut id = GUID::zeroed();
    let mut kind = DEVPROPTYPE::default();
    let mut len = 16;
    // SAFETY: valid terminated instance from enumeration and GUID-sized output.
    unsafe {
        if CM_Locate_DevNodeW(&mut node, PCWSTR(wide.as_ptr()), CM_LOCATE_DEVNODE_NORMAL)
            != CR_SUCCESS
            || CM_Get_DevNode_PropertyW(
                node,
                &DEVPKEY_Device_ContainerId,
                &mut kind,
                Some((&mut id as *mut GUID).cast()),
                &mut len,
                0,
            ) != CR_SUCCESS
            || kind != DEVPROP_TYPE_GUID
            || len != 16
            || id == GUID::zeroed()
        {
            return Err(Error::other("Missing controller container"));
        }
    }
    Ok(id)
}
fn find(id: GUID) -> io::Result<IMMDevice> {
    // SAFETY: active apartment. COM interfaces remain scoped to this worker.
    // Endpoint IDs are system allocated and released immediately after conversion.
    unsafe {
        let mm: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(Error::other)?;
        let list = mm
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .map_err(Error::other)?;
        let mut found = None;
        for index in 0..list.GetCount().map_err(Error::other)? {
            let dev = list.Item(index).map_err(Error::other)?;
            let ptr = dev.GetId().map_err(Error::other)?;
            let path = ptr.to_string();
            CoTaskMemFree(Some(ptr.0.cast()));
            let guid =
                instance_container(&format!(r"SWD\MMDEVAPI\{}", path.map_err(Error::other)?));
            if guid.ok() == Some(id) && found.replace(dev).is_some() {
                return Err(Error::other("Ambiguous controller audio"));
            }
        }
        found.ok_or(Error::other(
            "Enable the DualSense audio device. No matching render endpoint.",
        ))
    }
}
struct Player {
    client: IAudioClient,
    render: IAudioRenderClient,
    capacity: u32,
}
impl Player {
    fn open(dev: IMMDevice) -> io::Result<Self> {
        // SAFETY: interface activation and mix format ownership follow WASAPI.
        // Check the extensible size before reading the channel mask and subtype.
        unsafe {
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(Error::other)?;
            let fmt = client.GetMixFormat().map_err(Error::other)?;
            if fmt.is_null() {
                return Err(Error::other("No controller mix format"));
            }
            let f = *fmt;
            let ok = f.nChannels == 4
                && f.nSamplesPerSec == 48000
                && f.nBlockAlign == 16
                && f.wBitsPerSample == 32
                && f.wFormatTag == 0xfffe
                && f.cbSize >= 22
                && {
                    let ext = fmt.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned();
                    let subtype = ext.SubFormat;
                    matches!(ext.dwChannelMask, 0x33 | 0x603)
                        && subtype == GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71)
                };
            let init =
                ok.then(|| client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 300_000, 0, fmt, None));
            CoTaskMemFree(Some(fmt.cast()));
            init.ok_or(Error::other("Controller needs four-channel 48 kHz audio"))?
                .map_err(Error::other)?;
            let render = client
                .GetService::<IAudioRenderClient>()
                .map_err(Error::other)?;
            let capacity = client.GetBufferSize().map_err(Error::other)?;
            client.Start().map_err(Error::other)?;
            Ok(Self {
                client,
                render,
                capacity,
            })
        }
    }
    fn submit(&self, frames: usize, mut data: impl Iterator<Item = [f32; 4]>) -> io::Result<()> {
        let mut remaining = frames;
        let mut start = std::time::Instant::now();
        while remaining != 0 {
            // SAFETY: one writer on the COM thread. Capacity and padding are in frames.
            // The verified float quad format provides exactly 4 samples for each frame.
            unsafe {
                let space = self
                    .capacity
                    .saturating_sub(self.client.GetCurrentPadding().map_err(Error::other)?);
                if space == 0 {
                    if start.elapsed() > Duration::from_millis(200) {
                        return Err(Error::other("Controller audio stalled"));
                    }
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                let n = remaining.min(space as usize);
                let buf = self.render.GetBuffer(n as u32).map_err(Error::other)?;
                if buf.is_null() {
                    return Err(Error::other("No render buffer"));
                }
                let dst = std::slice::from_raw_parts_mut(buf.cast::<[f32; 4]>(), n);
                for frame in dst {
                    *frame = data.next().unwrap_or_default();
                }
                self.render
                    .ReleaseBuffer(n as u32, 0)
                    .map_err(Error::other)?;
                remaining -= n;
                start = std::time::Instant::now();
            }
        }
        Ok(())
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: stop the same client before releasing its COM references.
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
pub fn run(c: &Choice, status: &Status, rx: Receiver<Block>) -> io::Result<()> {
    let _com = Apartment::new()?;
    if c.target != polygon_probe::device::qualification::DUALSENSE {
        return Err(Error::other("Unsupported audio source"));
    }
    let id = container(c)?;
    let mut player = None;
    let mut next_check = std::time::Instant::now();
    while !status.stop.load(Ordering::Acquire) {
        if player.is_none() && std::time::Instant::now() >= next_check {
            next_check = std::time::Instant::now() + Duration::from_secs(2);
            player = find(id).and_then(Player::open).ok();
            status
                .audio_ready
                .store(player.is_some(), Ordering::Release);
        }
        if let Ok(block) = rx.recv_timeout(Duration::from_millis(25)) {
            let frames = block.frames();
            if let Some(p) = &player {
                if p.submit(frames, block.samples()).is_ok() {
                    status.rendered.fetch_add(frames as u64, Ordering::Relaxed);
                } else {
                    player = None;
                    status.audio_ready.store(false, Ordering::Release);
                }
            } else {
                // No fallback endpoint. Complete the virtual transport at stream pace.
                std::thread::sleep(block.duration());
            }
            block.complete()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use polygon_probe::{device, output, profile::Profile};
    #[test]
    #[ignore = "temporary virtual audio interface and silent PCM round trip"]
    fn silent_audio() {
        let c = device::identify_key("054C:0CE6:03").unwrap().choice;
        let status = Status::default();
        let rx = status.enable_audio().unwrap();
        let _com = Apartment::new().unwrap();
        let physical = container(&c).unwrap();
        let physical_available = find(physical).is_ok();
        println!("Physical render endpoint active: {physical_available}");
        std::thread::scope(|scope| {
            let renderer = scope.spawn(|| {
                if !physical_available {
                    while !status.stop.load(Ordering::Acquire) {
                        if let Ok(b) = rx.recv_timeout(Duration::from_millis(25)) {
                            let n = b.frames();
                            std::thread::sleep(b.duration());
                            b.complete()?;
                            status.rendered.fetch_add(n as u64, Ordering::Relaxed);
                        }
                    }
                    return Ok(());
                }
                let r = run(&c, &status, rx);
                if r.is_err() {
                    status.cancel()
                }
                r
            });
            let route = scope
                .spawn(|| output::route(&c, Profile::default().compile().unwrap(), &status, false));
            let result = (|| -> io::Result<()> {
                let mut failure = Error::other("No virtual audio target");
                for _ in 0..80 {
                    if route.is_finished() || renderer.is_finished() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(150));
                    let dev = match device::virtual_audio_choice()
                        .and_then(|v| container(&v))
                        .and_then(|id| {
                            if id == physical {
                                Err(Error::other("Wrong container"))
                            } else {
                                find(id)
                            }
                        }) {
                        Ok(d) => d,
                        Err(e) => {
                            failure = e;
                            continue;
                        }
                    };
                    let player = Player::open(dev)?;
                    player.submit(24000, std::iter::repeat([0.; 4]))?;
                    std::thread::sleep(Duration::from_millis(250));
                    return Ok(());
                }
                Err(failure)
            })();
            status.cancel();
            let a = renderer.join().unwrap();
            let r = route.join().unwrap();
            let frames = status.rendered.load(Ordering::Relaxed);
            println!(
                "Render {a:?}, input {r:?}, virtual {result:?}, HID {}, PCM {frames}",
                status.delivered.load(Ordering::Relaxed)
            );
            a.unwrap();
            r.unwrap();
            result.unwrap();
            assert!(frames >= 20480);
        });
    }
}
