//! Scroll injection through the `org.freedesktop.portal.RemoteDesktop` portal.
//!
//! Starting a session asks the user for permission (KDE shows a dialog). With
//! `persist_mode = ExplicitlyRevoked` the portal returns a restore token which
//! lets later sessions start without asking again.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use ashpd::desktop::remote_desktop::{
    Axis, DeviceType, NotifyPointerAxisOptions, RemoteDesktop, SelectDevicesOptions,
};
use ashpd::desktop::{PersistMode, Session};

use super::ScrollInjector;

/// Where the restore token is kept (project-local for the prototype).
pub fn token_path() -> PathBuf {
    PathBuf::from("out").join("remote-desktop.token")
}

/// A started RemoteDesktop session with pointer access.
pub struct PortalScroll {
    proxy: RemoteDesktop,
    session: Session<RemoteDesktop>,
    /// Use `NotifyPointerAxis` (smooth) instead of `NotifyPointerAxisDiscrete`.
    smooth: bool,
}

impl PortalScroll {
    /// Creates and starts a session; may show a permission dialog.
    /// Fails if the user does not answer within `timeout`.
    pub async fn start(timeout: Duration, smooth: bool) -> Result<Self> {
        let proxy = RemoteDesktop::new()
            .await
            .context("RemoteDesktop portal not available")?;
        eprintln!("RemoteDesktop portal version {}", proxy.version());
        let session = proxy.create_session(Default::default()).await?;

        let token = std::fs::read_to_string(token_path())
            .ok()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty());
        eprintln!(
            "restore token: {}",
            if token.is_some() {
                "found, reusing"
            } else {
                "none"
            }
        );
        proxy
            .select_devices(
                &session,
                SelectDevicesOptions::default()
                    .set_devices(DeviceType::POINTER)
                    .set_persist_mode(PersistMode::ExplicitlyRevoked)
                    .set_restore_token(token.as_deref()),
            )
            .await?
            .response()
            .context("SelectDevices rejected")?;

        eprintln!("starting session (a permission dialog may appear)...");
        let started = tokio::time::timeout(timeout, async {
            proxy
                .start(&session, None, Default::default())
                .await?
                .response()
        })
        .await
        .map_err(|_| anyhow!("no answer to the permission dialog within {timeout:?}"))?
        .context("RemoteDesktop Start was denied or failed")?;

        eprintln!("granted devices: {:?}", started.devices());
        if let Some(new_token) = started.restore_token() {
            crate::output::write_file(&token_path(), new_token.as_bytes())?;
            eprintln!("saved restore token to {}", token_path().display());
        } else {
            eprintln!("portal returned no restore token");
        }
        Ok(Self {
            proxy,
            session,
            smooth,
        })
    }

    pub async fn close(self) -> Result<()> {
        self.session.close().await?;
        Ok(())
    }
}

impl ScrollInjector for PortalScroll {
    async fn scroll(&mut self, clicks: u32, down: bool, delay: Duration) -> Result<()> {
        let step = if down { 1 } else { -1 };
        for _ in 0..clicks {
            if self.smooth {
                let options = NotifyPointerAxisOptions::default().set_finish(true);
                self.proxy
                    .notify_pointer_axis(&self.session, 0.0, f64::from(step) * 15.0, options)
                    .await
                    .context("NotifyPointerAxis failed")?;
            } else {
                self.proxy
                    .notify_pointer_axis_discrete(
                        &self.session,
                        Axis::Vertical,
                        step,
                        Default::default(),
                    )
                    .await
                    .context("NotifyPointerAxisDiscrete failed")?;
            }
            tokio::time::sleep(delay).await;
        }
        Ok(())
    }
}
