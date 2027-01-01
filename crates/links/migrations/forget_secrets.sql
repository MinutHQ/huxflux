-- Without its sign-in, the hub ends the link by itself, and the user links it again.
UPDATE links_systems SET token = NULL;
UPDATE links_bots SET key = NULL;
