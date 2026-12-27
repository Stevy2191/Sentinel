-- Phase 5, I2: which install token an agent came with, so that "Add a server"
-- can say which servers arrived with the command it shows. Kept while the
-- token is, also for one that waits for approval.
ALTER TABLE agents ADD COLUMN token_id BIGINT REFERENCES agent_tokens (id) ON DELETE SET NULL;
CREATE INDEX agents_token ON agents (token_id) WHERE token_id IS NOT NULL;
