//! The project model, edit commands, undo/redo and autosave.
//!
//! - [`time`]: exact time and frame rates (fractions, never floats).
//! - [`ids`]: one id type per kind of thing.
//! - [`look`]: how a clip's picture is placed, cut and coloured.
//! - [`keyframes`]: how a clip's look changes over time.
//! - [`ramp`]: how a clip's speed changes over time (speed ramps).
//! - [`sound`]: how loud a clip is, its pan and its fades.
//! - [`track_sound`]: a track's role, pan, effects and lines, and the master's compressor and limiter.
//! - [`library`]: labels, custom lists and notes on the project's media.
//! - [`global_labels`]: label names and colours offered in every project.
//! - [`model`]: projects, timelines, tracks, clips, media, labels, the region.
//! - [`disk`]: whole-or-nothing writes, and a keeper that writes one small file at a time, newest last.
//! - [`file`]: the versioned project file, atomic saves and migrations.
//! - [`animate`]: setting a clip's look at a moment, keyframes added, removed and reset.
//! - [`command`]: every change is a `Command` applied to a snapshot.
//! - [`tracks`]: adding, removing, renaming and hiding tracks.
//! - `layers`: laying a file over a track and moving a clip between tracks, with sound that finds a free place.
//! - [`history`]: unlimited undo and redo over snapshots.
//! - [`document`]: an open project on disk, with the autosave journal and crash recovery.
//! - [`versions`]: named copies of a project to go back to.
//! - [`package`]: the project and the media it uses, copied into one folder that opens anywhere.
//! - [`prune`]: the media no timeline uses, taken out of the project.
//! - [`side_files`]: the files that belong to a project besides the project file.
//! - [`templates`]: stretches of a timeline saved to drop into any project.

pub mod animate;
pub mod animations;
pub mod clip_clipboard;
mod clip_edits;
pub mod clip_fx;
pub mod clipboard;
pub mod command;
pub(crate) mod defaults;
pub mod disk;
pub mod document;
mod edits;
pub mod effects;
pub mod fades;
pub mod file;
pub mod global_labels;
pub mod grade;
pub mod history;
pub mod ids;
mod journal_sync;
pub mod keyframes;
mod layers;
pub mod library;
mod line_up;
pub mod linking;
pub mod look;
pub mod looks;
pub mod model;
pub mod package;
pub mod prune;
pub mod ramp;
pub mod recipes;
pub mod same;
pub mod side_files;
pub mod sound;
pub mod templates;
pub mod time;
pub mod timelines;
pub mod titles;
pub mod track_sound;
pub mod tracks;
pub mod transitions;
pub mod versions;

pub use clip_clipboard::CopiedClips;
pub use clipboard::CopiedKeyframes;
pub use command::{Command, Edge};
pub use document::{Document, OpenCheck, Opened, Recovery, thumbnail_path, view_path};
pub use effects::{Effect, EffectId, EffectKind, Effects};
pub use global_labels::{GlobalLabel, GlobalLabels};
pub use grade::{ColorRange, Curve, Curves, Grade, GradeLayer, Mask, MaskShape, Primary, Wheel};
pub use history::History;
pub use ids::{ClipId, LabelId, LinkId, MediaId, MediaLabelId, MediaListId, SequenceId, TrackId};
/// The shared list a project's tracks and clips are kept in.
pub use imbl::Vector;
pub use keyframes::{Ease, Keyframe, Keyframes, LookField};
pub use library::{Library, MediaLabel, MediaList, MediaUse};
pub use look::Look;
pub use model::BlendMode;
pub use model::FrameBlend;
pub use model::{
    AudioStream, Clip, ClipKind, Fingerprint, LabelColor, MediaInfo, MediaKind, MediaRef, Project, Region,
    Sequence, SequenceSettings, TimelineLabel, Track, TrackKind, VideoStream,
};
pub use ramp::{Ramp, SpeedKey};
pub use side_files::SideFile;
pub use sound::{ClipLines, Sound};
pub use templates::Template;
pub use time::{Rate, Speed, Time};
pub use titles::{Title, TitleStyle};
pub use track_sound::{MasterSound, TrackRole, TrackSound};
pub use transitions::{Transition, TransitionKind};

/// File extension for project files, without the dot.
pub const FILE_EXTENSION: &str = brand::PROJECT_FILE_EXTENSION;
