//! Plays the instruments of Tonemill for a page.
//!
//! The page starts this program once, with the sample rate as its argument. The program prints the
//! place of the function [`turn`] in its table of functions and ends, but its memory stays, and with it
//! the engine. From then on the page calls that function: the program reads one command, and prints
//! the answer.
//!
//! | Command | Answer |
//! |---|---|
//! | `catalog` | All instruments with their presets and melodies, and all effects |
//! | `prepare` | The state, once nothing takes long to select any more |
//! | `select <instrument>`, with a preset on the next line | The state |
//! | `effect <effect>`, with a preset on the next line, or without an effect | The state |
//! | `with <on or off>`, `equal <on or off>` | The state, with the effect or without it, and with both equally loud |
//! | `load`, with a [`text`] from the next line on | The state, and what of the text does not count |
//! | `set <part> <name> = <value>`, as in a text | The state |
//! | `reset <part> <name>`, where a part is `instrument` or `effect` | The state |
//! | `text` | The instrument and the effect as a text |
//! | `look`, with a MIDI file from the next line on | Nothing, if it can be played |
//! | `file`, with a MIDI file from the next line on | The state, with this file in the place of a melody |
//! | `parts <numbers>` | The state, with only these parts of the file |
//! | `play`, `stop`, `melody <name>`, `tempo <number>`, `speed <percent>`, `transpose <number>` | The state |
//! | `seek <seconds>` | The state, with the melody at this place |
//! | `compute <samples>` | A line of JSON, and the sound: 32-bit floats, first left and then right |
//!
//! All answers are JSON. That to a command which fails has a field `error`. A command is a text, but
//! a file in it can be anything.

mod effects;
mod engine;
mod instruments;
mod json;
mod loudness;
mod melodies;
mod midi;
mod score;
mod state;
mod text;

use std::cell::RefCell;
use std::env;
use std::io::{self, Read as _, Write as _};
use std::process::ExitCode;

use tonemill::SampleRate;

use engine::{Computed, Engine, Part};
use json::Json;

thread_local! {
    /// There is one thread, and one engine for as long as the page is open.
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

fn main() -> ExitCode {
    let rate = env::args().nth(1).and_then(|rate| rate.parse().ok());
    let engine = rate
        .and_then(SampleRate::new)
        .ok_or_else(|| "the argument has to be the sample rate in hertz".to_owned())
        .and_then(Engine::new);
    match engine {
        Ok(engine) => {
            ENGINE.set(Some(engine));
            let place = turn as extern "C" fn() as usize;
            print(place.to_string().as_bytes());
            ExitCode::SUCCESS
        }
        Err(error) => {
            // Nothing is left to do if this fails too.
            let _ = writeln!(io::stderr(), "{error}");
            ExitCode::FAILURE
        }
    }
}

/// Reads a command, and prints the answer.
extern "C" fn turn() {
    let mut command = Vec::new();
    let read = io::stdin().read_to_end(&mut command);
    let answer = ENGINE.with_borrow_mut(|engine| match (engine, read) {
        (Some(engine), Ok(_)) => answer(engine, &command),
        _ => Err("The engine has not started, or the command cannot be read.".to_owned()),
    });
    print(&answer.unwrap_or_else(|error| {
        let error = Json::Object(vec![("error", Json::Text(error))]);
        error.to_string().into_bytes()
    }));
}

fn print(bytes: &[u8]) {
    let mut output = io::stdout().lock();
    // The page takes everything. If it did not, there would be nobody to tell.
    let _ = output.write_all(bytes).and_then(|()| output.flush());
}

fn answer(engine: &mut Engine, command: &[u8]) -> Result<Vec<u8>, String> {
    let mut halves = command.splitn(2, |byte| *byte == b'\n');
    let [line, file] = [(); 2].map(|()| halves.next().unwrap_or_default());
    let as_text = |bytes| std::str::from_utf8(bytes).map_err(|_| "The command is no text.");
    let line = as_text(line)?;
    let (word, argument) = line.split_once(' ').unwrap_or((line, ""));
    let no_number = || format!("“{argument}” is no number.");
    let number = || argument.parse().map_err(|_| no_number());
    let mut problems = Vec::new();
    match word {
        "catalog" => return Ok(state::catalog(engine.types()).to_string().into_bytes()),
        "compute" => return Ok(sound(&engine.compute(number()?)?)),
        "text" => {
            let text = Json::Object(vec![("text", Json::Text(engine.text()?))]);
            return Ok(text.to_string().into_bytes());
        }
        "prepare" => engine.prepare()?,
        "select" => {
            let instrument = instruments::find(argument);
            let instrument = instrument.ok_or_else(|| format!("There is no “{argument}”."))?;
            engine.select(instrument, as_text(file)?)?;
        }
        "effect" if argument.is_empty() => engine.select_effect(None, "")?,
        "effect" => {
            let effect = effects::find(argument);
            let effect = effect.ok_or_else(|| format!("There is no “{argument}”."))?;
            engine.select_effect(Some(effect), as_text(file)?)?;
        }
        "with" => engine.set_with(is_on(argument)?)?,
        "equal" => engine.set_equal(is_on(argument)?)?,
        "load" => problems = engine.load(as_text(file)?)?,
        "look" => {
            engine.look(file)?;
            return Ok(Json::Object(Vec::new()).to_string().into_bytes());
        }
        "file" => engine.open(file)?,
        "parts" => {
            let parts = argument.split_whitespace().map(str::parse);
            let parts: Result<Vec<_>, _> = parts.collect();
            engine.choose_parts(&parts.map_err(|_| no_number())?)?;
        }
        "set" => {
            let (key, value) = argument.split_once('=').ok_or("A value is missing.")?;
            let (part, key) = part(key.trim())?;
            problems = engine.set(part, key, value)?;
        }
        "reset" => {
            let (part, key) = part(argument)?;
            problems = engine.reset(part, key)?;
        }
        "play" => engine.play()?,
        "stop" => engine.stop()?,
        "melody" => engine.choose(argument)?,
        "tempo" => engine.set_tempo(number()?)?,
        "seek" => engine.seek(argument.parse().map_err(|_| no_number())?)?,
        "speed" => engine.set_speed(number()?)?,
        "transpose" => engine.transpose(argument.parse().map_err(|_| no_number())?)?,
        _ => return Err(format!("There is no command “{word}”.")),
    }
    Ok(state::state(engine, problems)?.to_string().into_bytes())
}

fn is_on(argument: &str) -> Result<bool, String> {
    match argument {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(format!("“{argument}” is not on or off.")),
    }
}

/// To which part something belongs, and the rest of its name.
fn part(key: &str) -> Result<(Part, &str), String> {
    let (part, key) = key.split_once(' ').unwrap_or((key, ""));
    match part {
        "instrument" => Ok((Part::Instrument, key)),
        "effect" => Ok((Part::Effect, key)),
        _ => Err(format!("“{part}” is no part of the sound.")),
    }
}

/// A line that says what belongs to the sound, and the sound itself.
fn sound(computed: &Computed) -> Vec<u8> {
    let mut bytes = state::computed(computed).to_string().into_bytes();
    bytes.push(b'\n');
    let samples = computed.channels.iter().flatten();
    bytes.extend(samples.flat_map(|sample| sample.to_le_bytes()));
    bytes
}
