CREATE TABLE push_subscriptions (
  endpoint TEXT PRIMARY KEY,
  p256dh TEXT NOT NULL,
  auth TEXT NOT NULL,
  app_origin TEXT NOT NULL,
  owner_generation INTEGER NOT NULL REFERENCES owner (generation) ON DELETE CASCADE
) STRICT;

CREATE TABLE notifications (
  audit_entry_id TEXT PRIMARY KEY REFERENCES audit_entries (id) ON DELETE CASCADE,
  message TEXT NOT NULL,
  details TEXT
) STRICT;
