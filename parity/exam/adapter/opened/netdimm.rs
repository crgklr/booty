
// --- added by the exam: calls onto private parts, nothing else ---
impl<N: Network> NetDimm<N> {
    /// `None` when there is no such call, or a number does not fit its argument.
    pub fn exam_private(&mut self, name: &str, args: &[i64]) -> Option<Result<Option<u32>>> {
        let byte = |i: usize| args.get(i).and_then(|&v| u8::try_from(v).ok());
        let nothing = |r: Result<()>| r.map(|()| None);
        Some(match name {
            "set_host_mode" => nothing(self.set_host_mode(byte(0)?)),
            "get_host_mode" => self.host_mode().map(|v| Some(v.into())),
            "set_dimm_mode" => nothing(self.set_dimm_mode(byte(0)?)),
            "get_dimm_mode" => self.dimm_mode().map(|v| Some(v.into())),
            "close" => nothing(self.close()),
            "restart" => nothing(self.restart()),
            "startup" => nothing(self.startup()),
            "host_control_read" => self.host_control_read().map(Some),
            "exchange_host_mode" => self.exchange_mode(7, byte(0)?, byte(1)?, "set host mode").map(|v| Some(v.into())),
            "exchange_dimm_mode" => self.exchange_mode(8, byte(0)?, byte(1)?, "set dimm mode").map(|v| Some(v.into())),
            "disable_crc_check" => nothing(self.disable_crc_check()),
            "enable_crc_check" => nothing(self.enable_crc_check()),
            "get_crc_information" => self.register(CRC_STATUS).map(Some),
            "get_game_size" => self.register(GAME_SIZE).map(Some),
            "set_information" => {
                nothing(self.set_information(u32::try_from(args[0]).ok()?, u64::try_from(args[1]).ok()?))
            }
            "set_time_limit" => nothing(self.send_time_limit(u32::try_from(args[0]).ok()?)),
            _ => return None,
        })
    }
}
