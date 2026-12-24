//! The driver of fixture mode: no browser and no provider. Passwords choose the
//! outcome, and each collector supplies the data a collection returns.
use super::{
    Provider, browseros,
    driver::{Collected, Command, Driver as Drives, Event, Pending, Run},
};
use crate::{Error, db::s, ensure};
use std::time::Duration;

pub struct Driver {
    provider: Provider,
    challenge: bool,
}
impl Driver {
    pub fn new(provider: Provider) -> Self {
        Self {
            provider,
            challenge: false,
        }
    }
}
impl Drives for Driver {
    fn request(&mut self, command: Command) -> Pending<'_, Event> {
        Box::pin(async move {
            match command {
                Command::Start { credentials, .. } | Command::Check { credentials } => {
                    let password = s(&credentials, "password");
                    // Gives authorization-race tests a provider wait they can revoke
                    // deterministically without contacting an outside service.
                    if password == "slow-valid-password" {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                    }
                    ensure(password != "invalid-password", "invalid_credentials", 409)?;
                    self.challenge = password == "require-verification";
                }
                Command::Verify { code } => {
                    ensure(self.challenge, "verification_not_requested", 409)?;
                    ensure(code == "123456", "invalid_verification_code", 409)?;
                    self.challenge = false;
                }
                _ => return Err(Error::new("verification_expired", 409)),
            }
            Ok(if self.challenge {
                Event::Challenge
            } else {
                Event::Ready
            })
        })
    }
    fn collect<'a>(&'a mut self, run: &'a Run<'a>) -> Pending<'a, Collected> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            self.provider.collector().fixture(run.timezone, run.request)
        })
    }
    fn browser(&self) -> Option<&browseros::Session> {
        None
    }
}
