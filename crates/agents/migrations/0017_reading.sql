-- Numbers of events, because these also count what isn't an entry, such as the end of a turn. 0 is before this
-- version, so everything from then counts as read.

-- The user has seen everything up to here.
ALTER TABLE agents ADD COLUMN read_to INTEGER NOT NULL DEFAULT 0;
-- The newest turn that finished or failed. What waits for an answer isn't in it.
ALTER TABLE agents ADD COLUMN news INTEGER NOT NULL DEFAULT 0;
-- When the user marked it as unread.
ALTER TABLE agents ADD COLUMN marked_unread INTEGER NOT NULL DEFAULT 0;
ALTER TABLE agents_entries ADD COLUMN seq INTEGER NOT NULL DEFAULT 0;
ALTER TABLE agents_questions ADD COLUMN seq INTEGER NOT NULL DEFAULT 0;

-- The user has seen that it failed, and leaves it like that.
ALTER TABLE agents_turns ADD COLUMN dismissed INTEGER NOT NULL DEFAULT 0;
