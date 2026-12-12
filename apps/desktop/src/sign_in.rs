//! Browser approval is separate from claiming an invitation. Once the board
//! request starts it may commit, so cancellation is offered only before that.
use super::{Board, Msg, Task, api};
use api::{PendingLogin, Social};

impl Board {
    pub(super) fn validate_workspace(&self) -> Result<(), &'static str> {
        // Once a personal workspace exists the account cannot join a team.
        if (self.show_invitation || !self.login.invitation.is_empty())
            && self.login.invitation.trim().is_empty()
        {
            return Err("Enter a team invitation or choose Remove invitation.");
        }
        if self.login.name.trim().len() > 100 {
            return Err("Display name must fit in 100 bytes.");
        }
        Ok(())
    }

    pub(super) fn start_social(&mut self, choice: Social) -> Task<Msg> {
        let Some(Ok(provider)) = self.provider.clone() else {
            return Task::none();
        };
        self.show_password = false;
        if let Err(error) = self.validate_workspace() {
            self.error = error.into();
            return Task::none();
        }
        match &self.providers {
            Some(Ok(available)) if available.contains(&choice) => {}
            Some(Ok(_)) => {
                self.error = format!(
                    "{} is off. For local setup, see supabase/README.md or continue with email.",
                    choice.name()
                );
                return Task::none();
            }
            Some(Err(_)) => {
                self.error.clear();
                self.providers = None;
                return Task::perform(async move { provider.providers().await }, Msg::Providers);
            }
            None => return Task::none(),
        }
        self.loading = true;
        self.login.password.clear();
        self.error.clear();
        self.generation += 1;
        let generation = self.generation;
        self.social = Some(choice);
        let (task, handle) = Task::perform(provider.social(choice), move |result| {
            Msg::BrowserReturned(generation, Box::new(result))
        })
        .abortable();
        self.browser_task = Some(handle.abort_on_drop());
        task
    }

    pub(super) fn browser_returned(
        &mut self,
        generation: u64,
        result: api::Result<PendingLogin>,
    ) -> Task<Msg> {
        if generation != self.generation || self.social.is_none() {
            // A callback may have completed while Cancel was queued.
            return match result {
                Ok(login) => Task::perform(login.cancel(), move |r| Msg::SignedOut(generation, r)),
                Err(_) => Task::none(),
            };
        }
        self.browser_task = None;
        self.social = None;
        match result {
            Err(error) => {
                self.loading = false;
                self.error = error;
            }
            Ok(login) => {
                self.loading = false;
                self.pending_login = Some(login);
                if self.login.invitation.is_empty() {
                    return self.finish_social();
                }
            }
        }
        Task::none()
    }

    fn remember_social_claim(&mut self, email: &str) {
        // Keep the failed-claim guard when switching from OAuth to a password.
        self.invitation_email =
            (!self.login.invitation.is_empty()).then(|| email.trim().to_owned());
    }

    pub(super) fn finish_social(&mut self) -> Task<Msg> {
        let Some(login) = self.pending_login.take() else {
            return Task::none();
        };
        self.remember_social_claim(login.email());
        self.loading = true;
        let generation = self.generation;
        Task::perform(
            login.finish(self.login.name.clone(), self.login.invitation.clone()),
            move |r| Msg::Connected(generation, Box::new(r)),
        )
    }

    pub(super) fn cancel_social(&mut self) -> Task<Msg> {
        if self.social.is_none() && self.pending_login.is_none() {
            return Task::none();
        }
        self.social = None;
        self.browser_task = None;
        self.loading = false;
        self.generation += 1;
        let generation = self.generation;
        match self.pending_login.take() {
            Some(login) => Task::perform(login.cancel(), move |r| Msg::SignedOut(generation, r)),
            None => Task::none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Board {
        Board {
            providers: Some(Ok(vec![Social::GitHub, Social::Google])),
            provider: Some(api::Supabase::new(
                "http://127.0.0.1:3300",
                "http://127.0.0.1:54321",
                "sb_publishable_fixture".into(),
            )),
            ..Board::default()
        }
    }

    #[test]
    fn cancelling_keeps_invitation_and_ignores_late_callback() {
        let mut board = board();
        let _ = board.update(Msg::ToggleInvitation);
        let _ = board.update(Msg::Invitation("invite".into()));
        let _ = board.update(Msg::TogglePassword);
        let _ = board.update(Msg::Password("fixture".into()));
        let attempt = board.update(Msg::Social(Social::GitHub));
        let generation = board.generation;
        assert!(board.loading && board.browser_task.is_some());
        assert!(board.login.password.is_empty() && !board.show_password);
        let _ = board.update(Msg::Social(Social::Google));
        assert_eq!(board.social, Some(Social::GitHub));
        let _ = board.update(Msg::CancelSocial);
        assert!(board.social.is_none() && board.browser_task.is_none() && !board.loading);
        drop(attempt);
        let _ = board.update(Msg::BrowserReturned(
            generation,
            Box::new(Err("late".into())),
        ));
        assert!(board.error.is_empty() && board.api.is_none());
        assert!(board.show_invitation);
        assert_eq!(board.login.invitation, "invite");
        let _ = board.update(Msg::ToggleInvitation);
        assert!(board.login.invitation.is_empty() && !board.show_invitation);
    }

    #[test]
    fn expanded_invitation_requires_a_code_for_email_and_browser() {
        for input in ["", "   "] {
            let mut board = board();
            let _ = board.update(Msg::ToggleInvitation);
            let _ = board.update(Msg::Invitation(input.into()));
            let _ = board.update(Msg::Email("user@example.org".into()));
            let _ = board.update(Msg::Password("fixture".into()));
            for msg in [Msg::Connect, Msg::Social(Social::Google)] {
                let _ = board.update(msg);
                assert!(
                    !board.loading && board.social.is_none() && board.error.contains("invitation")
                );
            }
        }
    }

    #[test]
    fn a_failed_social_claim_cannot_transfer_to_a_different_password_account() {
        let mut board = board();
        let _ = board.update(Msg::ToggleInvitation);
        let _ = board.update(Msg::Invitation("invite".into()));
        board.remember_social_claim("first@example.org");
        let _ = board.update(Msg::Connected(
            board.generation,
            Box::new(Err(api::OFFLINE.into())),
        ));
        let _ = board.update(Msg::Email("second@example.org".into()));
        let _ = board.update(Msg::Password("fixture".into()));
        let _ = board.update(Msg::Connect);
        assert!(!board.loading && board.error.contains("Email changed"));
    }

    #[test]
    fn discovery_failure_allows_retry_without_promising_a_browser() {
        let mut board = board();
        let _ = board.update(Msg::Providers(Err(api::OFFLINE.into())));
        let _ = board.update(Msg::Social(Social::GitHub));
        assert!(board.providers.is_none() && board.social.is_none() && board.error.is_empty());
        let _ = board.update(Msg::Providers(Ok(vec![Social::GitHub])));
        let _ = board.update(Msg::Social(Social::GitHub));
        assert_eq!(board.social, Some(Social::GitHub));
    }

    #[test]
    fn disabled_provider_preserves_the_email_form() {
        let mut board = board();
        board.providers = Some(Ok(vec![]));
        let _ = board.update(Msg::Password("fixture".into()));
        let _ = board.update(Msg::TogglePassword);
        let _ = board.update(Msg::Social(Social::GitHub));
        assert!(!board.show_password && board.social.is_none() && !board.loading);
        assert_eq!(board.login.password, "fixture");
        assert!(board.error.contains("GitHub"));
    }
}
