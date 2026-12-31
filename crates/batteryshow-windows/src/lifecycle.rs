//! Single-window policy. No lock is held while calling into the event loop.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Phase {
    #[default]
    Closed,
    Opening,
    Open,
    Closing,
    Reopen,
    Exiting,
}

#[derive(Clone, Copy)]
pub enum Request {
    Open,
    Toggle,
    Dismiss,
    LoadFailed,
    Exit,
}

#[derive(PartialEq, Eq, Debug)]
pub enum Effect {
    Create,
    Destroy,
    Focus,
    Exit,
    None,
}

impl Phase {
    pub fn request(&mut self, request: Request) -> Effect {
        use Phase::*;
        let (next, effect) = match (*self, request) {
            (Exiting, _) => return Effect::None,
            (_, Request::Exit) => (Exiting, Effect::Exit),
            (Closed, Request::Open | Request::Toggle) => (Opening, Effect::Create),
            (Opening | Open, Request::LoadFailed) => (Closing, Effect::Destroy),
            (Open, Request::Dismiss | Request::Toggle) => (Closing, Effect::Destroy),
            (Open, Request::Open) => (Open, Effect::Focus),
            // A native menu takes focus before returning its selected item.
            // Finish destroying the old WebView before using the same label.
            (Closing, Request::Open) => (Reopen, Effect::None),
            _ => return Effect::None,
        };
        *self = next;
        effect
    }

    pub fn opened(&mut self) -> bool {
        if *self != Self::Opening {
            return false;
        }
        *self = Self::Open;
        true
    }

    pub fn closed(&mut self) -> bool {
        let reopen = *self == Self::Reopen;
        if *self != Self::Exiting {
            *self = Self::Closed;
        }
        reopen
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_clicks_do_not_duplicate_windows() {
        let mut phase = Phase::default();
        for _ in 0..20 {
            assert_eq!(phase.request(Request::Toggle), Effect::Create);
            assert_eq!(phase.request(Request::Open), Effect::None);
            assert!(phase.opened());
            assert_eq!(phase.request(Request::Open), Effect::Focus);
            assert_eq!(phase.request(Request::Dismiss), Effect::Destroy);
            assert_eq!(phase.request(Request::Toggle), Effect::None);
            phase.closed();
        }
    }
    #[test]
    fn menu_request_during_focus_loss_reopens_only_after_destroy() {
        let mut phase = Phase::Open;
        assert_eq!(phase.request(Request::Dismiss), Effect::Destroy);
        assert_eq!(phase.request(Request::Open), Effect::None);
        assert_eq!(phase, Phase::Reopen);
        assert!(phase.closed());
        assert_eq!(phase.request(Request::Open), Effect::Create);
        assert!(phase.opened());
        assert_eq!(phase.request(Request::Exit), Effect::Exit);
        assert!(!phase.closed());
    }

    #[test]
    fn a_failed_page_can_be_closed_and_retried_from_the_tray() {
        for mut phase in [Phase::Opening, Phase::Open] {
            assert_eq!(phase.request(Request::LoadFailed), Effect::Destroy);
            assert_eq!(phase.request(Request::LoadFailed), Effect::None);
            assert!(!phase.opened());
            assert!(!phase.closed());
            assert_eq!(phase.request(Request::LoadFailed), Effect::None);
            assert_eq!(phase.request(Request::Open), Effect::Create);
            assert!(phase.opened());
        }
    }

    #[test]
    fn failure_can_retry_but_exit_cannot_reopen() {
        let mut phase = Phase::default();
        assert_eq!(phase.request(Request::Open), Effect::Create);
        phase.closed();
        assert_eq!(phase.request(Request::Open), Effect::Create);
        assert_eq!(phase.request(Request::Exit), Effect::Exit);
        assert!(!phase.opened());
        phase.closed();
        assert_eq!(phase.request(Request::Open), Effect::None);
    }
}
