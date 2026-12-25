//! Scroll injection spike: sending mouse wheel clicks to whatever is under
//! the pointer, for a future scrolling-screenshot feature.

pub mod fake_input;
pub mod portal;

use std::time::Duration;

use anyhow::Result;

/// A way to inject vertical wheel clicks.
#[allow(async_fn_in_trait)] // Used only inside this crate with concrete types.
pub trait ScrollInjector {
    /// Sends `clicks` discrete wheel clicks (positive = scroll down),
    /// pausing `delay` between them.
    async fn scroll(&mut self, clicks: u32, down: bool, delay: Duration) -> Result<()>;
}
