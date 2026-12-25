//! Noise-control and equalizer worker shared by the Linux and macOS apps.
//!
//! The headset serves one control session at a time, so a single thread owns
//! it. The session stays open briefly between commands for responsiveness and
//! is then released so Sound Connect on a phone can connect.
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use sonyctl_mdr::commands::{NcasmState, Session, SessionError, MDR_RFCOMM_CHANNEL};
use sonyctl_mdr::dsee::Dsee;
use sonyctl_mdr::eq::{EqCapability, EqPreset, EqState};
use sonyctl_mdr::multipoint::Device;
use sonyctl_mdr::sidetone::Sidetone;

const IDLE_RELEASE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Refresh,
    SetNcasm(NcasmState),
    SelectPreset(EqPreset),
    SetBands(EqPreset, Vec<i8>),
    /// Like `SetBands`, but first reports the curve being overwritten.
    #[cfg(target_os = "macos")]
    ReplaceBands(EqPreset, Vec<i8>),
    /// Play audio from the connected device with this address.
    #[cfg(target_os = "macos")]
    SwitchDevice(String),
    #[cfg(target_os = "macos")]
    SetDsee(bool),
    #[cfg(target_os = "macos")]
    SetSidetone(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundState {
    pub ncasm: NcasmState,
    /// None if the headset has no supported equalizer.
    pub eq: Option<(EqCapability, EqState)>,
    /// None if the headset does not support DSEE.
    pub dsee: Option<Dsee>,
    /// None if the headset has no sidetone setting.
    pub sidetone: Option<Sidetone>,
    pub codec: Option<&'static str>,
    /// Devices currently connected to the headset.
    pub devices: Vec<Device>,
}

/// State read after a command, and what went wrong, if anything. Both are
/// present when a change is rejected but the headset is still reachable.
#[derive(Debug, Clone, Default)]
pub struct Update {
    pub state: Option<SoundState>,
    pub error: Option<String>,
    /// The stored curve a `ReplaceBands` command set out to overwrite.
    pub replaced: Option<(EqPreset, Vec<i8>)>,
}

#[derive(Clone)]
pub struct Sound(mpsc::Sender<Command>);

impl Sound {
    /// Start the worker. `notify` runs on the worker thread after each command.
    pub fn start(mac: String, notify: impl Fn(Update) + Send + 'static) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("sonyctl-sound".into())
            .spawn(move || run(&mac, &rx, notify))?;
        Ok(Self(tx))
    }

    pub fn send(&self, command: Command) {
        let _ = self.0.send(command);
    }
}

struct Link {
    session: Session,
    capability: Option<EqCapability>,
    replaced: Option<(EqPreset, Vec<i8>)>,
    /// Cleared if the headset does not answer codec and device queries, so
    /// that later commands do not wait for them again.
    multipoint: bool,
    /// Likewise for DSEE and sidetone queries.
    dsee: bool,
    sidetone: bool,
}

impl Link {
    fn open(mac: &str) -> Result<Self, SessionError> {
        let mut session = Session::open(mac, MDR_RFCOMM_CHANNEL)?;
        let capability = match session.eq_capability() {
            Ok(capability) => Some(capability),
            Err(e @ SessionError::Io(_)) => return Err(e),
            Err(_) => None,
        };
        Ok(Self {
            session,
            capability,
            replaced: None,
            multipoint: true,
            dsee: true,
            sidetone: true,
        })
    }

    fn apply(&mut self, command: &Command) -> Result<(), SessionError> {
        match (command, &self.capability) {
            (Command::SetNcasm(state), _) => self.session.set_ncasm(*state).map(drop),
            (Command::SelectPreset(preset), Some(capability)) => {
                self.session.set_eq(capability, *preset, None).map(drop)
            }
            (Command::SetBands(preset, bands), Some(capability)) => self
                .session
                .set_eq(capability, *preset, Some(bands))
                .map(drop),
            #[cfg(target_os = "macos")]
            (Command::ReplaceBands(preset, bands), Some(capability)) => {
                // Selecting the preset makes the headset report its curve.
                let old = self.session.set_eq(capability, *preset, None)?;
                self.replaced = Some((*preset, old.bands));
                self.session
                    .set_eq(capability, *preset, Some(bands))
                    .map(drop)
            }
            #[cfg(target_os = "macos")]
            (Command::SetDsee(enabled), _) => self.session.set_dsee(*enabled),
            #[cfg(target_os = "macos")]
            (Command::SetSidetone(enabled), _) => self.session.set_sidetone(*enabled),
            #[cfg(target_os = "macos")]
            (Command::SwitchDevice(address), _) => {
                let devices = self.session.devices()?;
                match devices
                    .iter()
                    .find(|d| d.connected && d.address == *address)
                {
                    Some(device) => self.session.switch_to(device),
                    None => Ok(()), // It disconnected; the new state shows that.
                }
            }
            _ => Ok(()),
        }
    }

    fn state(&mut self) -> Result<SoundState, SessionError> {
        let ncasm = self.session.get_ncasm()?;
        let eq = match &self.capability {
            Some(capability) => Some((capability.clone(), self.session.get_eq(capability)?)),
            None => None,
        };
        let dsee = match self.dsee.then(|| self.session.dsee()).transpose() {
            Ok(dsee) => dsee,
            Err(e @ SessionError::Io(_)) => return Err(e),
            Err(_) => {
                self.dsee = false;
                None
            }
        };
        let sidetone = match self.sidetone.then(|| self.session.sidetone()).transpose() {
            Ok(sidetone) => sidetone,
            Err(e @ SessionError::Io(_)) => return Err(e),
            Err(_) => {
                self.sidetone = false;
                None
            }
        };
        let (codec, devices) = match self.connections() {
            Ok(connections) => connections,
            Err(e @ SessionError::Io(_)) => return Err(e),
            Err(_) => {
                self.multipoint = false;
                Default::default()
            }
        };
        Ok(SoundState {
            ncasm,
            eq,
            dsee,
            sidetone,
            codec,
            devices,
        })
    }

    fn connections(&mut self) -> Result<(Option<&'static str>, Vec<Device>), SessionError> {
        if !self.multipoint {
            return Ok(Default::default());
        }
        let codec = self.session.codec()?;
        let mut devices = self.session.devices()?;
        devices.retain(|d| d.connected);
        Ok((codec, devices))
    }
}

fn run(mac: &str, commands: &mpsc::Receiver<Command>, notify: impl Fn(Update)) {
    let mut link: Option<Link> = None;
    loop {
        let next = if link.is_some() {
            commands.recv_timeout(IDLE_RELEASE)
        } else {
            commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match next {
            Ok(command) => notify(execute(mac, &mut link, &command)),
            Err(RecvTimeoutError::Timeout) => link = None,
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn execute(mac: &str, link: &mut Option<Link>, command: &Command) -> Update {
    // An idle session may have been dropped by the headset; retry on a new one.
    let mut retry = link.is_some();
    let mut replaced = None;
    loop {
        let result = attempt(mac, link, command);
        match result {
            Ok(mut update) => {
                update.replaced = replaced.or(update.replaced);
                return update;
            }
            Err(error) => {
                // Keep the first reading: a retry may see the new curve.
                if let Some(old) = link.take().and_then(|link| link.replaced) {
                    replaced.get_or_insert(old);
                }
                if !std::mem::take(&mut retry) {
                    return Update {
                        state: None,
                        error: Some(error.to_string()),
                        replaced,
                    };
                }
            }
        }
    }
}

fn attempt(mac: &str, link: &mut Option<Link>, command: &Command) -> Result<Update, SessionError> {
    let link = match link {
        Some(link) => link,
        None => link.insert(Link::open(mac)?),
    };
    let error = match link.apply(command) {
        Ok(()) => None,
        Err(e @ SessionError::Io(_)) => return Err(e),
        Err(e) => Some(e.to_string()),
    };
    Ok(Update {
        state: Some(link.state()?),
        error,
        replaced: link.replaced.take(),
    })
}
