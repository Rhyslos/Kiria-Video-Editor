//! Effect recipes: effects that go together kept to put on any picture in
//! one step (the media drawer's Recipes group), the ones the app comes
//! with and the person's own.
//!
//! The person's belong to them, not to a project, like looks and
//! templates: one small file, `effect-recipes.ron` in the app's data
//! folder, with its own format version. A recipe keeps each effect's
//! settings only (not whether it was switched off, nor its keyframes);
//! putting one on adds its effects after the picture's own (ordinary,
//! undoable `AddEffect`s in one step), so a project never depends on the
//! file and removing a recipe leaves the clips it was put on as they are.
//!
//! ```ron
//! (
//!   format_version: 1,
//!   recipes: [
//!     (name: "My facecam", effects: [Corners((radius: 200000)), Outline((width: 100000, colour: (red: 1000000, green: 1000000, blue: 1000000)))]),
//!   ],
//! )
//! ```

use crate::effects::{
    Amount, EffectKind, Effects, Flow, Glitch, Glow, Grain, Scanlines, Shake, Split, Strobe, Tape, Vignette,
};
use crate::file::FileKind;
use crate::look::ONE;
use diag::{AppError, Explain};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The format this build writes.
pub const FORMAT_VERSION: u32 = 1;

/// The file's name in the app's data folder.
pub const FILE_NAME: &str = "effect-recipes.ron";

/// The longest name a recipe may have.
pub const NAME_LIMIT: usize = 40;

/// A recipe: a name and the effects it puts on, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipe {
    pub name: String,
    pub effects: Vec<EffectKind>,
}

/// The person's own recipes, in the order they were kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recipes {
    pub recipes: Vec<Recipe>,
}

#[derive(Serialize)]
struct FileOut<'a> {
    format_version: u32,
    recipes: &'a [Recipe],
}

#[derive(Deserialize)]
struct FileIn {
    #[allow(dead_code)]
    format_version: u32,
    recipes: Vec<Recipe>,
}

const RECIPES: FileKind = FileKind {
    newer: |version, current| {
        AppError::new("Your effect recipes were saved by a newer version")
            .why(format!("They use format {version}; this version reads up to format {current}."))
            .fix("Update the app. Until then the recipes the app comes with work, and the file is left as it is.")
    },
    damaged,
    no_step: |_| damaged(),
};

fn damaged() -> AppError {
    AppError::new("Your effect recipes can't be read")
        .why("The file holding them is damaged.")
        .fix("Delete effect-recipes.ron in the app's data folder and keep them again. Clips they were put on are not affected.")
}

/// Where the file is.
pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

impl Recipes {
    /// Reads the person's recipes: none when there is no file yet; refused
    /// when it was written by a newer version or is damaged (the file is
    /// then left as it is).
    pub fn load(data_dir: &Path) -> diag::Result<Recipes> {
        let file = path(data_dir);
        if !file.exists() {
            return Ok(Recipes::default());
        }
        let text = std::fs::read_to_string(&file).or_explain(|| {
            AppError::new("Your effect recipes can't be read")
                .why(format!("{} could not be read.", file.display()))
                .fix("Check that the app's data folder can be read.")
        })?;
        Recipes::parse(&text)
    }

    /// Reads them from a file's text; any recipe whose settings are out of
    /// range makes the whole file damaged.
    pub fn parse(text: &str) -> diag::Result<Recipes> {
        let file: FileIn = crate::file::versioned_from_str(text, FORMAT_VERSION, &[], &RECIPES)?;
        for recipe in &file.recipes {
            for kind in &recipe.effects {
                kind.check().map_err(|_| damaged())?;
            }
        }
        Ok(Recipes {
            recipes: file.recipes,
        })
    }

    pub fn to_string(&self) -> diag::Result<String> {
        let config = ron::ser::PrettyConfig::new().indentor("  ".to_owned());
        ron::ser::to_string_pretty(
            &FileOut {
                format_version: FORMAT_VERSION,
                recipes: &self.recipes,
            },
            config,
        )
        .or_explain(|| {
            AppError::new("Your effect recipes can't be saved")
                .why("They could not be turned into file text.")
        })
    }

    /// Writes them to the app's data folder, whole or not at all. Touches
    /// the disk: call it from a worker.
    pub fn save(&self, data_dir: &Path) -> diag::Result<()> {
        let explain = || {
            AppError::new("Your effect recipes can't be saved")
                .why(format!("Writing to {} failed.", data_dir.display()))
                .fix("Check that the disk is not full and that the app's data folder can be written to.")
        };
        std::fs::create_dir_all(data_dir).or_explain(explain)?;
        crate::disk::write_atomic(&path(data_dir), self.to_string()?.as_bytes()).or_explain(explain)
    }

    /// Keeps the effects of `effects` that are switched on, with their
    /// settings at `at` (a moment of the clip's file), as a recipe named
    /// `name` (one with that name, in any capitals, is replaced).
    pub fn add(&mut self, name: &str, effects: &Effects, at: crate::time::Time) -> diag::Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(AppError::new("A recipe needs a name").fix("Type at least one letter."));
        }
        if name.chars().count() > NAME_LIMIT {
            return Err(AppError::new("That name is too long")
                .why(format!("Names are up to {NAME_LIMIT} characters."))
                .fix("Use a shorter name."));
        }
        let kinds: Vec<EffectKind> = effects.applied().map(|e| e.kind_at(at)).collect();
        if kinds.is_empty() {
            return Err(AppError::new("There's nothing to keep")
                .why("The picture has no effects switched on.")
                .fix("Add the effects you want together first."));
        }
        let recipe = Recipe {
            name: name.to_owned(),
            effects: kinds,
        };
        let lower = name.to_lowercase();
        match self.recipes.iter_mut().find(|r| r.name.to_lowercase() == lower) {
            Some(kept) => *kept = recipe,
            None => self.recipes.push(recipe),
        }
        Ok(())
    }

    /// Stops keeping the recipe named `name`.
    pub fn remove(&mut self, name: &str) {
        let lower = name.trim().to_lowercase();
        self.recipes.retain(|r| r.name.to_lowercase() != lower);
    }
}

/// The recipes the app comes with.
pub fn built_in() -> Vec<Recipe> {
    let recipe = |name: &str, effects: Vec<EffectKind>| Recipe {
        name: name.to_owned(),
        effects,
    };
    vec![
        recipe(
            "Retro tape",
            vec![
                EffectKind::Tape(Tape::USUAL),
                EffectKind::Scanlines(Scanlines::USUAL),
                EffectKind::Grain(Grain::USUAL),
            ],
        ),
        recipe(
            "Dream",
            vec![
                EffectKind::Glow(Glow::USUAL),
                EffectKind::Drift(Flow {
                    amount: ONE / 4,
                    size: ONE * 7 / 10,
                    speed: ONE / 4,
                }),
                EffectKind::Vignette(Vignette::USUAL),
            ],
        ),
        recipe(
            "Horror",
            vec![
                EffectKind::Mono(Amount { amount: ONE }),
                EffectKind::Grain(Grain::USUAL),
                EffectKind::Vignette(Vignette {
                    amount: ONE * 8 / 10,
                    ..Vignette::USUAL
                }),
            ],
        ),
        recipe(
            "Hype",
            vec![
                EffectKind::Shake(Shake::USUAL),
                EffectKind::Split(Split::USUAL),
                EffectKind::Glitch(Glitch::USUAL),
            ],
        ),
        recipe(
            "Rave",
            vec![
                EffectKind::Strobe(Strobe {
                    amount: ONE * 7 / 10,
                    rate: ONE * 7 / 14,
                }),
                EffectKind::Split(Split::USUAL),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_recipe_the_app_comes_with_can_be_used() {
        let recipes = built_in();
        assert!(recipes.len() >= 4);
        for recipe in &recipes {
            assert!(!recipe.effects.is_empty(), "{}", recipe.name);
            for kind in &recipe.effects {
                kind.check()
                    .unwrap_or_else(|e| panic!("{}: {}", recipe.name, e.report()));
            }
        }
    }

    #[test]
    fn kept_and_read_back_with_only_what_is_switched_on() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Recipes::load(dir.path()).unwrap(), Recipes::default());
        let (effects, off) = Effects::default().with_added(EffectKind::Vignette(Vignette::USUAL));
        let (mut effects, _) = effects.with_added(EffectKind::Grain(Grain::USUAL));
        effects.0.iter_mut().find(|e| e.id == off).unwrap().off = true;
        let mut recipes = Recipes::default();
        recipes
            .add(" Grainy ", &effects, crate::time::Time::ZERO)
            .unwrap();
        assert_eq!(recipes.recipes[0].effects, vec![EffectKind::Grain(Grain::USUAL)]);
        recipes.add("grainy", &effects, crate::time::Time::ZERO).unwrap();
        assert_eq!(recipes.recipes.len(), 1, "one name once");
        assert_eq!(recipes.recipes[0].name, "grainy", "the newer replaces it");
        recipes.save(dir.path()).unwrap();
        assert_eq!(Recipes::load(dir.path()).unwrap(), recipes);
        recipes.remove("GRAINY");
        assert!(recipes.recipes.is_empty());
        assert!(recipes.add("  ", &effects, crate::time::Time::ZERO).is_err());
        assert!(
            recipes
                .add("None", &Effects::default(), crate::time::Time::ZERO)
                .is_err(),
            "nothing to keep"
        );
        std::fs::write(path(dir.path()), "(format_version: 99, recipes: [])").unwrap();
        assert!(Recipes::load(dir.path()).is_err(), "newer is refused");
    }

    #[test]
    fn settings_out_of_range_are_refused() {
        let text = "(format_version: 1, recipes: [(name: \"Bad\", effects: [Mono((amount: 9000000))])])";
        assert!(Recipes::parse(text).is_err());
    }
}
