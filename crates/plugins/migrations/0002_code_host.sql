-- Where the user's own code host is, for a plugin that lets them say so.
ALTER TABLE plugins ADD COLUMN address TEXT;
