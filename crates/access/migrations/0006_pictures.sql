-- Bots are connections with a name and a picture. Nothing links a system any more.
ALTER TABLE access_connections ADD COLUMN picture TEXT;
UPDATE access_connections SET picture = (SELECT picture FROM access_bots WHERE connection = id);
DROP TABLE access_bots;
DROP TABLE access_links;
-- They have the sign-ins of systems that were linked, and the crate that they belonged to is gone.
DROP TABLE IF EXISTS links_calls;
DROP TABLE IF EXISTS links_talks;
DROP TABLE IF EXISTS links_bots;
DROP TABLE IF EXISTS links_systems;
