-- What a node's install script reports about updates (gx_proto::update::UpdateInfo);
-- NULL when the node was not installed by the script.
ALTER TABLE nodes ADD COLUMN update_info JSONB;
