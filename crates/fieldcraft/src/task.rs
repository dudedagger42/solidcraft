//! What a solve needs and nothing else: plain data, so it can run anywhere.
use std::io::{self, Read, Write};
use std::sync::Arc;

use fieldcraft_library::geometry::BodyData;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::names::Names;
use crate::{Design, Outcome, Study, find, simulations};

/// A study with the bodies it is of.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub study: Study,
    bodies: Vec<BodyData>,
}

/// All of a [`Task`] but the solids, which follow as they are.
#[derive(Serialize, Deserialize)]
struct Head {
    study: Study,
    bodies: Vec<(String, Vec<(String, bool)>)>,
}

impl Task {
    /// The study with the bodies it takes from `design`.
    pub fn new(study: Study, design: &Design) -> Result<Self, String> {
        let study = study.renewed();
        let simulation = find(&study.simulation).ok_or_else(|| unknown(&study.simulation))?;
        let bodies = simulation
            .bodies(&study.setup)
            .iter()
            .map(|name| design.body_data(name).ok_or_else(|| format!("The design has no body called {name}."))?.map_err(|e| e.to_string()))
            .collect::<Result<_, String>>()?;
        Ok(Self { study, bodies })
    }

    /// Solve it here and now. FieldCraft's commands report to the progress in scope.
    pub fn solve(self) -> Result<Outcome, String> {
        let Self { mut study, mut bodies } = self;
        let names = Names::code(&mut study, &mut bodies);
        let solved = Design::from_bodies("Study", bodies).map_err(|e| e.to_string()).and_then(|design| simulations::solve(&study, Arc::new(design)));
        let mut outcome = solved.map_err(|why| names.back(&why))?;
        outcome.body = names.back(&outcome.body);
        outcome.warnings.iter_mut().for_each(|warning| *warning = names.back(warning));
        Ok(outcome)
    }

    /// The names of its bodies and faces, to turn back what the solver says while it runs.
    pub(crate) fn names(&self) -> Names {
        Names::of(&self.bodies)
    }

    pub(crate) fn write(&self, to: &mut impl Write) -> io::Result<()> {
        let bodies = self.bodies.iter().map(|b| (b.name.clone(), b.faces.clone())).collect();
        write_json(to, &Head { study: self.study.clone(), bodies })?;
        self.bodies.iter().try_for_each(|b| write_frame(to, &b.brep))?;
        to.flush()
    }

    pub(crate) fn read(from: &mut impl Read) -> io::Result<Self> {
        let head: Head = read_json(from)?;
        let bodies = head.bodies.into_iter().map(|(name, faces)| Ok(BodyData { name, faces, brep: read_frame(from)? })).collect::<io::Result<_>>()?;
        Ok(Self { study: head.study, bodies })
    }
}

pub(crate) fn unknown(simulation: &str) -> String {
    format!("This version has no simulation called {simulation}.")
}

/// The largest frame read: a length beyond it is not one of ours.
const MAX_FRAME: u64 = 4 << 30;

fn write_frame(to: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    to.write_all(&(bytes.len() as u64).to_le_bytes())?;
    to.write_all(bytes)
}

fn read_frame(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0; 8];
    from.read_exact(&mut length)?;
    let length = u64::from_le_bytes(length);
    if length > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "a frame longer than any of ours"));
    }
    // Grown as it arrives: a wrong length costs no memory.
    let mut bytes = Vec::new();
    if from.take(length).read_to_end(&mut bytes)? as u64 != length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}

pub(crate) fn write_json(to: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    write_frame(to, &serde_json::to_vec(value)?)
}

pub(crate) fn read_json<T: DeserializeOwned>(from: &mut impl Read) -> io::Result<T> {
    Ok(serde_json::from_slice(&read_frame(from)?)?)
}
