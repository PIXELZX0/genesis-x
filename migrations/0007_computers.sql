-- Computers (the table keeps its old name, vms) are containers on a node, or a whole
-- node: `host` computers run directly on the node, and a node has at most one.
ALTER TABLE vms ADD COLUMN kind TEXT NOT NULL DEFAULT 'container' CHECK (kind IN ('container', 'host'));
CREATE UNIQUE INDEX vms_one_host_per_node ON vms (node_id) WHERE kind = 'host';
-- What a node reported it can do (gx_proto::node::FEATURE_*).
ALTER TABLE nodes ADD COLUMN features TEXT[] NOT NULL DEFAULT '{}';
