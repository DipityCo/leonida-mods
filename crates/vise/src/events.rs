//! Listening to VISE's event bus: named messages with JSON in them, which
//! plugins, Luau scripts and VISE itself send.

use crate::{Error, Host, Inbox, Result, sys};
use std::ffi::c_void;

/// The events of one name, as a `static`: [`Host::subscribe`] to it in
/// [`Plugin::init`](crate::Plugin::init), then [`drain`](Self::drain) it in
/// [`Plugin::tick`](crate::Plugin::tick), where what they are about can be
/// acted on.
///
/// ```no_run
/// use vise::{EventInbox, Host, NativeInvoker, Plugin, PluginInfo};
///
/// static SPAWNS: EventInbox = EventInbox::new("vise:vehicle_spawn");
///
/// struct Spotter;
///
/// impl Plugin for Spotter {
///     const INFO: PluginInfo = PluginInfo::new("spotter", "1.0.0", "me");
///
///     fn init(host: Host) -> vise::Result<Self> {
///         host.subscribe(&SPAWNS)?;
///         Ok(Self)
///     }
///
///     fn tick(&mut self, _: NativeInvoker<'_>, _: f64) -> vise::Result<()> {
///         for json in SPAWNS.drain() {
///             // {"kind":"vehicle","model":"0x…",…}
///         }
///         Ok(())
///     }
/// }
/// ```
#[derive(Debug)]
pub struct EventInbox {
    name: &'static str,
    payloads: Inbox<String>,
}

/// Events held until they are drained; more are dropped.
const CAPACITY: usize = 64;

impl EventInbox {
    /// For the events called exactly `name`, e.g. `"vise:vehicle_spawn"`.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            payloads: Inbox::new(CAPACITY),
        }
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Takes the JSON of each event since the last call, oldest first; empty
    /// text for one sent without any. It keeps 64 at most.
    pub fn drain(&self) -> Vec<String> {
        self.payloads.drain()
    }
}

impl Host {
    /// Collects the events `events` is for, until the plugin is shut down.
    /// Call it once for each. Needs [`Capability::Events`](crate::Capability::Events).
    pub fn subscribe(&self, events: &'static EventInbox) -> Result<()> {
        self.try_with_raw(|api| {
            let subscribe = api.subscribe_event.ok_or(Error::NotSupported)?;
            let user: *mut c_void = std::ptr::from_ref(events).cast_mut().cast();
            let mut handle = sys::vise_handle_t::default();
            // SAFETY: `ctx` is from the same table, `handle` a valid
            // out-pointer, and `receive` takes `user`, which is 'static. VISE
            // drops the subscription when it shuts the plugin down.
            Error::check(unsafe {
                subscribe(
                    api.ctx,
                    sys::vise_str_view_t::from_str(events.name),
                    Some(receive),
                    user,
                    &mut handle,
                )
            })
        })
    }
}

unsafe extern "C" fn receive(
    user: *mut c_void,
    _name: sys::vise_str_view_t,
    payload: sys::vise_str_view_t,
) {
    // SAFETY: `user` is the `&'static EventInbox` given to `subscribe`.
    let events = unsafe { &*user.cast::<EventInbox>() };
    // SAFETY: VISE's view is readable for this call.
    let payload = unsafe { payload.as_bytes() };
    events
        .payloads
        .push(String::from_utf8_lossy(payload).into_owned());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::HostSlot;
    use std::ptr::NonNull;
    use std::sync::Mutex;

    type Subscription = (String, sys::vise_event_fn, usize);

    unsafe extern "C" fn subscribe_event(
        ctx: *mut c_void,
        name: sys::vise_str_view_t,
        callback: sys::vise_event_fn,
        user: *mut c_void,
        out: *mut sys::vise_handle_t,
    ) -> sys::vise_status_t {
        // SAFETY: the test's own table: `ctx` is its list, the rest is valid.
        unsafe {
            let name = String::from_utf8(name.as_bytes().to_vec()).unwrap();
            let list = &*ctx.cast::<Mutex<Vec<Subscription>>>();
            list.lock().unwrap().push((name, callback, user as usize));
            *out = sys::vise_handle_t {
                id: 1,
                generation: 1,
            };
        }
        sys::VISE_OK
    }

    #[test]
    fn events_wait_for_the_tick() {
        static SLOT: HostSlot = HostSlot::new("Test");
        static EVENTS: EventInbox = EventInbox::new("test:event");
        static SUBSCRIBED: Mutex<Vec<Subscription>> = Mutex::new(Vec::new());

        // SAFETY: every field is a nullable pointer or integer.
        let mut api: sys::vise_host_api_v1 = unsafe { std::mem::zeroed() };
        // SAFETY: `api` outlives the slot's use of it.
        let host = unsafe { SLOT.open(NonNull::from(&api)) };
        assert_eq!(host.subscribe(&EVENTS), Err(Error::NotSupported));
        SLOT.close();

        api.ctx = std::ptr::from_ref(&SUBSCRIBED).cast_mut().cast();
        api.subscribe_event = Some(subscribe_event);
        // SAFETY: as above.
        let host = unsafe { SLOT.open(NonNull::from(&api)) };
        assert_eq!(host.subscribe(&EVENTS), Ok(()));

        let (name, callback, user) = SUBSCRIBED.lock().unwrap().pop().unwrap();
        assert_eq!((name.as_str(), EVENTS.name()), ("test:event", "test:event"));
        let send = |payload: sys::vise_str_view_t| {
            let name = sys::vise_str_view_t::from_str(EVENTS.name());
            // SAFETY: as VISE calls it.
            unsafe { callback.unwrap()(user as *mut c_void, name, payload) }
        };
        assert!(EVENTS.drain().is_empty());
        send(sys::vise_str_view_t::from_str(r#"{"n":1}"#));
        send(sys::vise_str_view_t::EMPTY);
        assert_eq!(EVENTS.drain(), [r#"{"n":1}"#, ""]);
        assert!(EVENTS.drain().is_empty());
        SLOT.close();
    }
}
