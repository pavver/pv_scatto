//! Scroll injection through KWin's `org_kde_kwin_fake_input` Wayland protocol.
//!
//! KWin only advertises this global to clients whose executable has a
//! `.desktop` file with `X-KDE-Wayland-Interfaces=org_kde_kwin_fake_input`.
//! No dialog is shown.

use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols_plasma::fake_input::client::org_kde_kwin_fake_input::OrgKdeKwinFakeInput;

use super::ScrollInjector;

/// `wl_pointer.axis` value for vertical scrolling.
const AXIS_VERTICAL: u32 = 0;
/// Scroll distance of one wheel click in `wl_pointer.axis` units
/// (libinput reports 15 degrees per click as 15.0).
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
pub struct FakeInputScroll {
    queue: EventQueue<State>,
    fake: OrgKdeKwinFakeInput,
}

impl FakeInputScroll {
    pub fn connect() -> Result<Self> {
        let conn = Connection::connect_to_env().context("cannot connect to Wayland display")?;
        let (globals, queue) =
            registry_queue_init::<State>(&conn).context("cannot read Wayland globals")?;
        let qh = queue.handle();
        let fake: OrgKdeKwinFakeInput = globals.bind(&qh, 1..=4, ()).map_err(|e| {
            anyhow!(
                "org_kde_kwin_fake_input not available ({e}); KWin hides it unless the \
                 binary's .desktop lists X-KDE-Wayland-Interfaces=org_kde_kwin_fake_input"
            )
        })?;
        fake.authenticate("pv_scatto".into(), "scrolling screenshot test".into());
        let mut this = Self { queue, fake };
        this.roundtrip()?;
        Ok(this)
    }

    fn roundtrip(&mut self) -> Result<()> {
        self.queue
            .roundtrip(&mut State)
            .context("Wayland roundtrip failed (compositor may have killed the connection)")?;
        Ok(())
    }

    /// Moves the pointer to absolute global logical coordinates (protocol v3+).
    pub fn move_pointer(&mut self, x: f64, y: f64) -> Result<()> {
        self.fake.pointer_motion_absolute(x, y);
        self.roundtrip()
    }
}

impl ScrollInjector for FakeInputScroll {
    async fn scroll(&mut self, clicks: u32, down: bool, delay: Duration) -> Result<()> {
        let value = if down { WHEEL_CLICK } else { -WHEEL_CLICK };
        for _ in 0..clicks {
            self.fake.axis(AXIS_VERTICAL, value);
            self.roundtrip()?;
            tokio::time::sleep(delay).await;
        }
        Ok(())
    }
}
