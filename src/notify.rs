use std::{
    ffi::c_void,
    io::{self, Error},
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;

struct Signal {
    stop: Arc<AtomicBool>,
    wake: Option<Box<dyn Fn() + Send + Sync>>,
}
pub struct Watch(HCMNOTIFICATION, *const Signal);
unsafe extern "system" fn changed(
    _: HCMNOTIFICATION,
    ptr: *const c_void,
    action: CM_NOTIFY_ACTION,
    _: *const CM_NOTIFY_EVENT_DATA,
    _: u32,
) -> u32 {
    if action == CM_NOTIFY_ACTION_DEVICEINSTANCEREMOVED {
        // SAFETY: the registration holds an Arc until callbacks have drained.
        let signal = unsafe { &*ptr.cast::<Signal>() };
        signal.stop.store(true, Ordering::Release);
        if let Some(wake) = &signal.wake {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(wake));
        }
    }
    0
}
impl Watch {
    pub fn new(instance: &str, stop: Arc<AtomicBool>) -> io::Result<Self> {
        Self::register(instance, stop, None)
    }
    pub fn register(
        instance: &str,
        stop: Arc<AtomicBool>,
        wake: Option<Box<dyn Fn() + Send + Sync>>,
    ) -> io::Result<Self> {
        let mut id = [0u16; 200];
        let n = instance.encode_utf16().take_while(|c| *c != 0).count();
        if n == 0 || n >= id.len() {
            return Err(Error::other("bad device ID"));
        }
        for (d, c) in id[..n].iter_mut().zip(instance.encode_utf16()) {
            *d = c
        }
        let filter = CM_NOTIFY_FILTER {
            cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINSTANCE,
            u: CM_NOTIFY_FILTER_0 {
                DeviceInstance: CM_NOTIFY_FILTER_0_2 { InstanceId: id },
            },
            ..Default::default()
        };
        let mut handle = null_mut();
        let p = Arc::into_raw(Arc::new(Signal { stop, wake }));
        // SAFETY: correct type and size, terminated ID, context remains live through unregister.
        let ret =
            unsafe { CM_Register_Notification(&filter, p.cast(), Some(changed), &mut handle) };
        if ret != CR_SUCCESS {
            // SAFETY: registration failed, no callback can use this reference.
            unsafe { drop(Arc::from_raw(p)) };
            return Err(Error::other(format!("CM registration failed {ret}")));
        }
        Ok(Self(handle, p))
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: owner thread unregisters once outside callback. If it fails,
        // retain context to avoid a dangling callback during process shutdown.
        unsafe {
            if CM_Unregister_Notification(self.0) == CR_SUCCESS {
                drop(Arc::from_raw(self.1))
            } else {
                eprintln!("CM notification cleanup failed")
            }
        }
    }
}
