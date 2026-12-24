-- A model rule is a graph now (runtime/rule_graph.rs): the request comes in at the start
-- node and follows the wires from model to model, one for when a model fails and one for
-- when its provider is at its limit. Splits spread conversations over their branches.
ALTER TABLE model_rules ADD COLUMN graph JSONB;

-- The rules there are, as graphs that do the same. Without positions the editor lays them out.
WITH m AS (
    SELECT mm.*, row_number() OVER (PARTITION BY rule_id ORDER BY position) AS n,
           count(*) OVER (PARTITION BY rule_id) AS total
    FROM model_rule_models mm
), nodes AS (
    SELECT r.id, jsonb_build_array(jsonb_build_object('id', 'start', 'type', 'start'))
        || CASE WHEN r.strategy = 'balance' AND EXISTS (SELECT 1 FROM m WHERE m.rule_id = r.id)
           THEN (SELECT jsonb_build_array(jsonb_build_object('id', 'split', 'type', 'split',
                     'weights', jsonb_agg(m.weight ORDER BY m.n), 'on_limit', r.on_limit))
                 FROM m WHERE m.rule_id = r.id)
           ELSE '[]' END
        || COALESCE((SELECT jsonb_agg(jsonb_build_object('id', 'm' || m.n, 'type', 'model',
                     'credential_id', m.credential_id, 'model', m.model) ORDER BY m.n)
                 FROM m WHERE m.rule_id = r.id), '[]') AS list
    FROM model_rules r
), edges AS (
    SELECT rule_id, jsonb_agg(e) AS list FROM (
        SELECT m.rule_id, jsonb_build_object('from', 'start', 'port', 'out', 'to',
                   CASE WHEN r.strategy = 'balance' THEN 'split' ELSE 'm1' END) AS e
        FROM m JOIN model_rules r ON r.id = m.rule_id WHERE m.n = 1
        UNION ALL
        SELECT m.rule_id, jsonb_build_object('from', 'split', 'port', (m.n - 1)::text, 'to', 'm' || m.n)
        FROM m JOIN model_rules r ON r.id = m.rule_id WHERE r.strategy = 'balance'
        UNION ALL
        SELECT m.rule_id, jsonb_build_object('from', 'm' || m.n, 'port', p.port, 'to', 'm' || (m.n + 1))
        FROM m JOIN model_rules r ON r.id = m.rule_id CROSS JOIN (VALUES ('fail'), ('limit')) AS p(port)
        WHERE r.strategy = 'order' AND m.n < m.total AND (p.port = 'fail' OR r.on_limit = 'next')
    ) all_edges GROUP BY rule_id
)
UPDATE model_rules r
SET graph = jsonb_build_object('nodes', nodes.list, 'edges', COALESCE(edges.list, '[]'))
FROM nodes LEFT JOIN edges ON edges.rule_id = nodes.id
WHERE nodes.id = r.id;

ALTER TABLE model_rules ALTER COLUMN graph SET NOT NULL, DROP COLUMN strategy, DROP COLUMN on_limit;
DROP TABLE model_rule_models;
