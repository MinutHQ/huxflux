CREATE INDEX tools_agents_by_project ON tools_agents (project) WHERE project IS NOT NULL;
