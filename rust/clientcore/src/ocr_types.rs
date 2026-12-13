/// One recognised line of text.
#[derive(Clone, Debug, PartialEq)]
pub struct OcrLine {
    pub text: String,
    /// Top of the line in the input image's pixels.
    pub top: f32,
    pub height: f32,
    /// Left edge of the line in the input image's pixels (0 when unknown).
    pub left: f32,
    /// Recognition confidence 0..1 when the engine reports one.
    pub confidence: Option<f32>,
}
