//! Rate adaptation from transport samples. Fixed rates never participate in backoff.
#[derive(Default)]
pub(super) struct Quality {
    last: Option<(u64, u64, u32)>,
    pub(super) jitter: u32,
    pub(super) loss_permille: u32,
    healthy: u8,
    auto: u32,
    pub(super) peak: u32,
}
impl Quality {
    pub(super) fn sample(&mut self, sent: u64, lost: u64, rtt: u32) {
        let Some((prev, errs, old)) = self.last.replace((sent, lost, rtt)) else {
            return;
        };
        let count = sent.saturating_sub(prev);
        self.jitter = (self.jitter * 3 + rtt.abs_diff(old)) / 4;
        self.loss_permille = if count >= 32 {
            (lost.saturating_sub(errs) * 1000 / count).min(1000) as u32
        } else {
            0
        };
        let limit = if self.loss_permille >= 50 || rtt >= 80 || self.jitter >= 18 {
            125
        } else if self.loss_permille >= 10 || rtt >= 35 || self.jitter >= 8 {
            250
        } else if rtt >= 20 || self.jitter >= 4 || self.loss_permille > 2 {
            500
        } else if rtt <= 6 && self.jitter <= 1 && self.loss_permille == 0 && count >= 256 {
            1000
        } else {
            500
        };
        let current = self.rate(0);
        if limit < current {
            self.auto = limit;
            self.healthy = 0;
        } else if limit > current
            && count >= 32
            && rtt < 20
            && self.jitter < 4
            && self.loss_permille <= 2
        {
            self.healthy += 1;
            if self.healthy >= if current == 500 { 5 } else { 3 } {
                self.auto = current * 2;
                self.healthy = 0;
            }
        } else {
            self.healthy = 0;
        }
    }
    pub(super) fn rate(&self, requested: u32) -> u32 {
        match requested {
            0 if self.auto != 0 => self.auto,
            0 => 500,
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Quality;
    #[test]
    fn automatic_rate_backs_off_and_waits_before_recovery() {
        let mut q = Quality::default();
        q.sample(0, 0, 5);
        q.sample(200, 4, 5);
        assert_eq!(q.rate(0), 250);
        assert_eq!(q.rate(1000), 1000);
        q.sample(400, 4, 5);
        q.sample(600, 4, 5);
        assert_eq!(q.rate(0), 250);
        q.sample(800, 4, 5);
        assert_eq!(q.rate(0), 500);
    }

    #[test]
    fn auto_needs_sustained_clean_active_link_and_backs_off_immediately() {
        let mut q = Quality::default();
        for i in 0..=5 {
            q.sample(i * 1000, 0, 3);
        }
        assert_eq!(q.rate(0), 1000);
        q.sample(6000, 70, 4);
        assert_eq!(q.rate(0), 125);
        assert_eq!(q.rate(8000), 8000);
        for _ in 0..9 {
            q.sample(6000, 70, 4);
        }
        assert_eq!(q.rate(0), 125);
    }
}
