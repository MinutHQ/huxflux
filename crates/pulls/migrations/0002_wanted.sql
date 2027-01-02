-- Looked up before every request, while most pull requests are closed and never wanted again.
CREATE INDEX pulls_wanted ON pulls (host, wanted, repository, number) WHERE wanted > 0;
