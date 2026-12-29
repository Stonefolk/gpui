use parking_lot::Mutex;
use std::sync::Arc;
use wayland_protocols::wp::{
    pointer_constraints::zv1::client::{zwp_locked_pointer_v1, zwp_pointer_constraints_v1},
    relative_pointer::zv1::client::{
        zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1, zwp_relative_pointer_v1,
    },
};

delegate_noop!(WaylandClientStatePtr: ignore zwp_pointer_constraints_v1::ZwpPointerConstraintsV1);
delegate_noop!(WaylandClientStatePtr: ignore ZwpRelativePointerManagerV1);

thread_local! {
    static CONNECTION: RefCell<Option<WaylandClientStatePtr>> = const { RefCell::new(None) };
}

/// A compositor-approved lock on the current seat, scoped to one surface.
pub struct PointerLock {
    client: WaylandClientStatePtr,
    lock: zwp_locked_pointer_v1::ZwpLockedPointerV1,
    relative: zwp_relative_pointer_v1::ZwpRelativePointerV1,
    motion: Motion,
}

type Motion = Arc<Mutex<PointerMotion>>;

#[derive(Default)]
pub enum PointerMotion {
    #[default]
    Pending,
    Locked([f32; 2]),
    Released,
}

impl PointerLock {
    pub fn acquire(window: gpui::WindowId) -> Option<Self> {
        let client = CONNECTION.with_borrow(Clone::clone)?;
        let connection = client.try_get_client()?;
        let mut state = connection.try_borrow_mut().ok()?;
        let focused = state.mouse_focused_window.as_ref()?;
        if focused.handle().window_id() != window || state.pointer_locked {
            return None;
        }
        let pointer = state.wl_pointer.as_ref()?;
        let globals = &state.globals;
        let manager = globals.relative_pointer.as_ref()?;
        let constraints = globals.constraints.as_ref()?;
        let motion = Motion::default();
        let lock = constraints.lock_pointer(
            &focused.surface(),
            pointer,
            None,
            zwp_pointer_constraints_v1::Lifetime::Oneshot,
            &globals.qh,
            motion.clone(),
        );
        let relative = manager.get_relative_pointer(pointer, &globals.qh, motion.clone());
        state.pointer_locked = true;
        Some(Self {
            client,
            lock,
            relative,
            motion,
        })
    }

    pub fn take_motion(&self) -> PointerMotion {
        match &mut *self.motion.lock() {
            PointerMotion::Pending => PointerMotion::Pending,
            PointerMotion::Released => PointerMotion::Released,
            PointerMotion::Locked(delta) => PointerMotion::Locked(std::mem::take(delta)),
        }
    }
}

impl Drop for PointerLock {
    fn drop(&mut self) {
        self.lock.destroy();
        self.relative.destroy();
        if let Some(client) = self.client.try_get_client() {
            let mut state = client.borrow_mut();
            state.pointer_locked = false;
            state.restore_cursor_after_hide();
        }
    }
}

impl Dispatch<zwp_locked_pointer_v1::ZwpLockedPointerV1, Motion> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        _: &zwp_locked_pointer_v1::ZwpLockedPointerV1,
        event: zwp_locked_pointer_v1::Event,
        motion: &Motion,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_locked_pointer_v1::Event;
        match event {
            Event::Locked => {
                this.get_client()
                    .borrow_mut()
                    .hide_cursor_until_mouse_moves();
                *motion.lock() = PointerMotion::Locked([0.; 2]);
            }
            Event::Unlocked => *motion.lock() = PointerMotion::Released,
            _ => {}
        }
    }
}

impl Dispatch<zwp_relative_pointer_v1::ZwpRelativePointerV1, Motion> for WaylandClientStatePtr {
    fn event(
        _: &mut Self,
        _: &zwp_relative_pointer_v1::ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        motion: &Motion,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion { dx, dy, .. } = event
            && let PointerMotion::Locked([x, y]) = &mut *motion.lock()
        {
            *x += dx as f32;
            *y += dy as f32;
        }
    }
}
