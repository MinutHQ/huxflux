//! How far the user has read a chat, on whichever device. Pure.

use huxflux_kernel::ProjectId;
use huxflux_tools::Role;
use serde::Serialize;
use utoipa::ToSchema;

/// The same on every device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = ChatReading)]
pub struct Reading {
    /// Show the chat as unread.
    pub unread: bool,
    /// Entries with a larger `seq` are new to the user.
    pub read_to: u64,
    /// The user marked it as unread. Don't mark it as read only because it is still on the screen.
    pub marked_unread: bool,
    /// A turn ended or something waits for an answer, and the user hasn't read the chat since. For a worker in a
    /// project, this doesn't make the chat unread, because its leader reads it.
    pub has_news: bool,
}

/// All of these are numbers of events, or 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Marks {
    pub(crate) read_to: u64,
    /// The newest thing that the user should see.
    pub(crate) news: u64,
    pub(crate) marked_unread: u64,
}

impl Marks {
    /// Also counts something that waits for an answer.
    pub(crate) fn with(self, waiting: Option<u64>) -> Self {
        Self { news: self.news.max(waiting.unwrap_or_default()), ..self }
    }

    pub(crate) fn reading(self, (role, project): (Role, Option<ProjectId>)) -> Reading {
        let has_news = self.news > self.read_to;
        let marked_unread = self.marked_unread > self.read_to;
        let is_led = project.is_some() && role != Role::Leader;
        Reading {
            unread: marked_unread || (has_news && !is_led),
            read_to: self.read_to,
            marked_unread,
            has_news,
        }
    }

    /// `None` if the user has read that far already. `last_entry` is the end of the transcript. Without that limit,
    /// something that hasn't happened yet could count as read.
    pub(crate) fn read(self, to: u64, last_entry: u64) -> Option<Self> {
        let end = last_entry.max(self.news).max(self.marked_unread);
        let read_to = to.min(end);
        (read_to > self.read_to).then_some(Self { read_to, ..self })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALONE: (Role, Option<ProjectId>) = (Role::Worker, None);

    #[test]
    fn a_chat_is_unread_from_its_news_until_that_is_read() {
        let marks = Marks { read_to: 3, news: 5, marked_unread: 0 };
        assert!(marks.reading(ALONE).unread);
        assert!(marks.read(4, 4).unwrap().reading(ALONE).unread, "the news came after what was read");
        assert!(!marks.read(5, 4).unwrap().reading(ALONE).unread);
        assert!(!Marks::default().reading(ALONE).unread);
        assert!(Marks::default().with(Some(1)).reading(ALONE).unread);
        assert_eq!(marks.with(Some(4)).news, 5);
    }

    #[test]
    fn reading_never_goes_back_or_ahead() {
        let marks = Marks { read_to: 3, news: 5, marked_unread: 0 };
        assert_eq!(marks.read(3, 9), None);
        assert_eq!(marks.read(0, 9), None);
        assert_eq!(marks.read(u64::MAX, 9).unwrap().read_to, 9);
        assert_eq!(marks.read(u64::MAX, 0).unwrap().read_to, 5);
        assert_eq!(marks.read(u64::MAX, 0).unwrap().read(u64::MAX, 0), None, "nothing is left to read");
    }

    #[test]
    fn a_worker_in_a_project_is_unread_only_if_the_user_said_so() {
        let project = Some(ProjectId::generate());
        let marks = Marks { read_to: 3, news: 5, marked_unread: 0 };
        for role in [Role::Worker, Role::WorkerWithTask] {
            let reading = marks.reading((role, project));
            assert!(!reading.unread && reading.has_news, "{role:?}");
        }
        assert!(marks.reading((Role::Leader, project)).unread);
        let marked = Marks { marked_unread: 4, ..marks }.reading((Role::Worker, project));
        assert!(marked.unread && marked.marked_unread);
    }

    #[test]
    fn an_old_message_that_the_chat_was_read_does_not_undo_the_mark() {
        let marks = Marks { read_to: 5, news: 5, marked_unread: 6 };
        assert_eq!(marks.read(5, 5), None);
        assert!(!marks.read(6, 5).unwrap().reading(ALONE).unread);
    }
}
