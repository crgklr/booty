
// --- added by the exam: calls onto private parts, nothing else ---
/// Sequence, id, length, and the parts by place.
pub type ExamPending = (u16, u16, u16, Vec<(u16, Vec<u8>)>);

impl Messenger {
    pub fn exam_set(&mut self, send: u16, receive: i64) {
        (self.send_sequence, self.receive_sequence) = (send, receive);
    }

    pub fn exam_state(&self) -> (u16, i64, Vec<ExamPending>) {
        let mut pending: Vec<ExamPending> = self
            .pending
            .iter()
            .map(|(&q, p)| (q, p.id, p.total, p.chunks.iter().map(|(&at, d)| (at, d.clone())).collect()))
            .collect();
        pending.sort();
        (self.send_sequence, self.receive_sequence, pending)
    }
}
