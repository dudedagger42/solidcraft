//! The colours a surface analysis is shaded in.

/// Surface analysis colours, straight sRGB 0..1 as the shader takes them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnalysisColors {
    /// Draft Analysis: at least the draft angle, between, at most minus the angle.
    pub draft: [[f32; 3]; 3],
    /// Accessibility Analysis: reachable, blocked.
    pub access: [[f32; 3]; 2],
    /// Curvature Map: flat, the middle of the scale, at or below the analysis radius. Dark blue
    /// to light yellow in one straight blend, so the lightness rises the whole way and the scale
    /// reads with hue lost too (#975).
    pub curvature: [[f32; 3]; 3],
    /// Thickness Analysis out-of-range clipped colours: below `min` (black) and above `max`
    /// (white). Both are achromatic so they read the same in every colour vision mode and in
    /// greyscale prints.
    pub thickness_clip: [[f32; 3]; 2],
    /// Stripe the negative draft and blocked faces too, so colour is not the only cue.
    pub hatch: bool,
}

impl AnalysisColors {
    /// The light theme's colours (no colour vision mode): what headless pictures use.
    pub const DEFAULT: AnalysisColors = AnalysisColors {
        draft: [[0.20, 0.75, 0.30], [0.95, 0.80, 0.15], [0.85, 0.22, 0.20]],
        access: [[0.20, 0.75, 0.30], [0.85, 0.22, 0.20]],
        curvature: [[0.08, 0.12, 0.45], [0.53, 0.51, 0.425], [0.98, 0.90, 0.40]],
        thickness_clip: [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]],
        hatch: false,
    };
}

/// The colours of a calculated result (a stress, a temperature) on its body: five of them, equally far
/// apart from the lowest value to the highest, with straight blends between them.
pub type ResultRamp = [[f32; 3]; 5];

/// Violet, blue, teal, green, yellow. The lightness rises the whole way for every eye and in grey, so
/// the higher of two places is the lighter one without a look at the key.
pub const RESULT_EVEN: ResultRamp = [[0.24, 0.02, 0.49], [0.16, 0.33, 0.68], [0.04, 0.61, 0.66], [0.25, 0.85, 0.45], [1.0, 0.94, 0.18]];

/// Blue, cyan, green, yellow, red: the colours many know from other results, and those of FieldCraft's
/// own app. The lightness rises and falls, so some of it looks alike with a colour vision loss.
pub const RESULT_RAINBOW: ResultRamp =
    [[0.169, 0.310, 0.847], [0.184, 0.722, 0.878], [0.235, 0.784, 0.392], [0.941, 0.824, 0.235], [0.878, 0.251, 0.180]];

/// Blue, pale blue, near white, orange, dark red: for values on both sides of zero, which is in the
/// middle. The lightness falls the same way to both sides, and their hues stay apart for every eye.
pub const RESULT_SIGNED: ResultRamp = [[0.05, 0.22, 0.55], [0.36, 0.62, 0.86], [0.94, 0.94, 0.92], [0.93, 0.56, 0.27], [0.56, 0.10, 0.08]];

impl Default for AnalysisColors {
    fn default() -> Self {
        AnalysisColors::DEFAULT
    }
}
