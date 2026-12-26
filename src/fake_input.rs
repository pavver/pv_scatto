//! Pointer, wheel and keyboard input through KWin's `org_kde_kwin_fake_input` Wayland protocol,
//! which KWin offers to unsandboxed clients without a prompt: the scrolling capture turns the
//! wheel with it, and the end-to-end example drives the overlay.

use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols_plasma::fake_input::client::org_kde_kwin_fake_input::OrgKdeKwinFakeInput;

/// The Linux input event code of the left mouse button.
const BTN_LEFT: u32 = 0x110;
/// `wl_pointer.axis` of vertical scrolling.
const VERTICAL: u32 = 0;
/// The axis value of one wheel click: libinput reports 15 degrees a click as 15.0.
const WHEEL_CLICK: f64 = 15.0;

struct State;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<OrgKdeKwinFakeInput, ()> for State {
    fn event(
        _: &mut Self,
        _: &OrgKdeKwinFakeInput,
        _: <OrgKdeKwinFakeInput as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// A bound fake-input object.
pub struct FakeInput {
    queue: EventQueue<State>,
    fake: OrgKdeKwinFakeInput,
}

impl FakeInput {
    pub fn connect() -> Result<Self> {
        let conn = Connection::connect_to_env().context("cannot connect to Wayland")?;
        let (globals, queue) = registry_queue_init::<State>(&conn)?;
        let fake: OrgKdeKwinFakeInput = globals
            .bind(&queue.handle(), 4..=4, ())
            .map_err(|e| anyhow!("org_kde_kwin_fake_input v4 is not available: {e}"))?;
        fake.authenticate(
            "pv_scatto".into(),
            "pointer, wheel and keyboard input".into(),
        );
        let mut this = Self { queue, fake };
        this.flush()?;
        Ok(this)
    }

    fn flush(&mut self) -> Result<()> {
        self.queue
            .roundtrip(&mut State)
            .context("Wayland roundtrip")?;
        sleep(Duration::from_millis(30));
        Ok(())
    }

    pub fn move_to(&mut self, x: f64, y: f64) -> Result<()> {
        self.fake.pointer_motion_absolute(x, y);
        self.flush()
    }

    pub fn button(&mut self, pressed: bool) -> Result<()> {
        self.fake.button(BTN_LEFT, u32::from(pressed));
        self.flush()
    }

    /// Turns the wheel over whatever is under the pointer by `clicks`; positive scrolls down.
    pub fn scroll(&mut self, clicks: i32) -> Result<()> {
        let click = WHEEL_CLICK.copysign(f64::from(clicks));
        for _ in 0..clicks.unsigned_abs() {
            self.fake.axis(VERTICAL, click);
            self.flush()?;
        }
        Ok(())
    }

    pub fn key(&mut self, key: u32) -> Result<()> {
        self.fake.keyboard_key(key, 1);
        self.flush()?;
        self.fake.keyboard_key(key, 0);
        self.flush()
    }
}
