
/// Added by the exam: a window onto a private function.
pub fn exam_patch<D: RomData>(image: &D, search: &[u8], replace: &[u8]) -> Result<Option<D>> {
    patch(image, search, replace)
}
