//! Echo and trails: a clip's picture seen with copies of itself at earlier
//! moments (`project::effects::Echo`). The copies are pictures of the clip
//! like the one at `at`, each read at its own moment of the file with that
//! moment's look and effects, so nothing about them is kept and preview
//! and export agree. Copies from before the clip starts are left out.

use project::effects::Echo;
use project::{Clip, MediaRef, Time};

use super::Layer;

/// `clip`'s echo, the last one switched on, if it has one.
fn echo_of(clip: &Clip, at: Time) -> Option<Echo> {
    let source = clip.source_at(at);
    clip.effects
        .applied()
        .filter_map(|effect| match effect.kind_at(source) {
            project::EffectKind::Echo(echo) => Some(echo),
            _ => None,
        })
        .last()
}

/// `now` (the clip's picture at `at`) with its echo's copies, in drawing
/// order, bottom first; `now` alone when it has none.
///
/// An echo mixes the picture and its copies: the oldest drawn as it is,
/// each newer one over it at `1 - 3/4 amount` of its opacity, so the
/// copies fade away the older they are. Trails draw the picture, then the
/// copies over it, oldest first, keeping only what in them is lighter, each
/// fainter the older it is.
pub(super) fn layers(clip: &Clip, media: &MediaRef, frame: (u32, u32), at: Time, now: Layer) -> Vec<Layer> {
    let Some(echo) = echo_of(clip, at) else {
        return vec![now];
    };
    let apart = echo.apart();
    let amount = super::fraction(echo.amount);
    if apart <= Time::ZERO || amount <= 0.0 {
        return vec![now];
    }
    let count = echo.count();
    // Oldest first.
    let copies: Vec<(u32, Layer)> = (1..=count)
        .rev()
        .filter_map(|k| {
            let when = at - apart.times(i64::from(k));
            (when >= clip.start)
                .then(|| super::layer(clip, media, frame, when))
                .flatten()
                .map(|layer| (k, layer))
        })
        .collect();
    if copies.is_empty() {
        return vec![now];
    }
    if echo.is_trails() {
        let mut drawn = vec![now];
        for (k, mut copy) in copies {
            let age = k as f32 / (count + 1) as f32;
            copy.opacity *= amount * (1.0 - age);
            copy.mode = render::Mode::Lighten;
            drawn.push(copy);
        }
        return drawn;
    }
    let newer = 1.0 - 0.75 * amount;
    let mut drawn = Vec::with_capacity(copies.len() + 1);
    for (index, (_, mut copy)) in copies.into_iter().enumerate() {
        if index > 0 {
            copy.opacity *= newer;
        }
        drawn.push(copy);
    }
    let mut now = now;
    now.opacity *= newer;
    drawn.push(now);
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;
    use project::EffectKind;
    use project::look::ONE;

    fn clip_with(echo: Option<Echo>) -> (project::Project, Clip, MediaRef) {
        let mut project = crate::frame::tests::project_with_a_long_clip();
        let clip = &mut project.sequences[0].video_tracks[0].clips[0];
        if let Some(echo) = echo {
            clip.effects = clip.effects.with_added(EffectKind::Echo(echo)).0;
        }
        let clip = clip.clone();
        let media = project.media[&clip.media].clone();
        (project, clip, media)
    }

    fn seen(echo: Option<Echo>, at: Time) -> Vec<Layer> {
        let (_, clip, media) = clip_with(echo);
        let now = crate::frame::layer(&clip, &media, (1920, 1080), at).unwrap();
        layers(&clip, &media, (1920, 1080), at, now)
    }

    #[test]
    fn no_echo_is_the_picture_alone() {
        assert_eq!(seen(None, Time::seconds(2)).len(), 1);
    }

    #[test]
    fn an_echo_mixes_copies_from_earlier_moments_oldest_first() {
        let echo = Echo {
            amount: ONE / 2,
            copies: ONE * 3 / 7,
            delay: ONE / 10,
            trails: 0,
        };
        let drawn = seen(Some(echo), Time::seconds(2));
        assert_eq!(drawn.len(), 5);
        let times: Vec<f64> = drawn.iter().map(|l| l.source_time.as_secs_f64()).collect();
        assert!(times.windows(2).all(|w| w[0] < w[1]), "{times:?}");
        assert!((times[4] - times[0] - 0.4).abs() < 1e-9, "{times:?}");
        assert_eq!(drawn[0].opacity, 1.0);
        assert!(drawn[1..].iter().all(|l| (l.opacity - 0.625).abs() < 1e-6));
        assert!(drawn.iter().all(|l| l.mode == render::Mode::Normal));
    }

    #[test]
    fn trails_keep_the_picture_and_lay_lighter_copies_over_it() {
        let echo = Echo {
            amount: ONE,
            copies: 0,
            delay: ONE / 5,
            trails: ONE,
        };
        let drawn = seen(Some(echo), Time::seconds(2));
        assert_eq!(drawn.len(), 2);
        assert_eq!(drawn[0].opacity, 1.0);
        assert_eq!(drawn[0].mode, render::Mode::Normal);
        assert_eq!(drawn[1].mode, render::Mode::Lighten);
        assert!((drawn[1].opacity - 0.5).abs() < 1e-6);
        assert!(drawn[1].source_time < drawn[0].source_time);
    }

    #[test]
    fn no_copies_from_before_the_clip() {
        let echo = Echo {
            delay: ONE / 2,
            ..Echo::USUAL
        };
        // Half a second in: one copy, at the very start.
        let drawn = seen(Some(echo), Time::from_ratio(1, 2).unwrap());
        assert_eq!(drawn.len(), 2);
        assert_eq!(drawn[0].source_time, Time::ZERO);
        // At the start: none.
        assert_eq!(seen(Some(echo), Time::ZERO).len(), 1);
    }
}
