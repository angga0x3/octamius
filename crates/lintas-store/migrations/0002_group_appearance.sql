-- Group appearance. Lines carry an identity in the route map and the sidebar,
-- so the code and the colour have to be stored rather than derived: two groups
-- with the same first letter must still be distinguishable.
ALTER TABLE groups ADD COLUMN code TEXT NOT NULL DEFAULT '';
ALTER TABLE groups ADD COLUMN color TEXT NOT NULL DEFAULT '';

UPDATE groups SET code = upper(substr(trim(name), 1, 1)) WHERE code = '';
UPDATE groups SET color = '#d4ff3a' WHERE color = '';