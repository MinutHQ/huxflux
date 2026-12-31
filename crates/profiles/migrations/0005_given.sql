-- Who can use a credential besides those whose profile has it: 'default', a project, an agent or the machine of a sandbox.
CREATE TABLE profiles_given (
    credential TEXT NOT NULL REFERENCES profiles_credentials (id) ON DELETE CASCADE,
    given_to TEXT NOT NULL,
    PRIMARY KEY (credential, given_to)
) STRICT, WITHOUT ROWID;
CREATE INDEX profiles_given_to ON profiles_given (given_to);
