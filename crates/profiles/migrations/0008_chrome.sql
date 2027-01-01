-- Whether an agent has a browser becomes which one: none, its own, or a tab in the user's Chrome.
ALTER TABLE profiles_access RENAME COLUMN browser TO had_browser;
ALTER TABLE profiles_access ADD COLUMN browser TEXT NOT NULL DEFAULT 'none';
UPDATE profiles_access SET browser = 'own' WHERE had_browser = 1;
ALTER TABLE profiles_access DROP COLUMN had_browser;
