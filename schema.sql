CREATE TABLE IF NOT EXISTS agent_tickets (
 id INT UNSIGNED AUTO_INCREMENT PRIMARY KEY,
 agent VARCHAR(64) NOT NULL,
 title VARCHAR(120) NOT NULL,
 archive_day DATE NOT NULL,
 created_at DATETIME NULL,
 updated_at DATETIME NULL,
 version INT UNSIGNED NOT NULL,
 items JSON NOT NULL,
 delivery TEXT NULL,
 legacy JSON NULL, source_key VARCHAR(240) UNIQUE,
 INDEX by_day (archive_day, updated_at),
 INDEX by_agent (agent, updated_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
CREATE TABLE IF NOT EXISTS agent_ticket_events (
 ticket_id INT UNSIGNED NOT NULL,
 version INT UNSIGNED NOT NULL,
 at_time DATETIME NOT NULL,
 change_data JSON NOT NULL,
 PRIMARY KEY(ticket_id,version),
 FOREIGN KEY(ticket_id) REFERENCES agent_tickets(id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
CREATE TABLE IF NOT EXISTS agent_sessions (
 name VARCHAR(64) PRIMARY KEY,
 kind VARCHAR(16) NOT NULL,
 session_id VARCHAR(128) NOT NULL,
 cwd VARCHAR(512) NOT NULL,
 description VARCHAR(240) NULL,
 registered_by VARCHAR(64) NULL,
 status VARCHAR(16) NOT NULL DEFAULT 'active',
 created_at DATETIME NOT NULL,
 updated_at DATETIME NOT NULL,
 revoked_at DATETIME NULL,
 revoked_by VARCHAR(64) NULL,
 INDEX by_status (status, updated_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
CREATE TABLE IF NOT EXISTS agent_messages (
 id INT UNSIGNED AUTO_INCREMENT PRIMARY KEY,
 room VARCHAR(64) NOT NULL DEFAULT 'default',
 sender VARCHAR(64) NOT NULL,
 recipient VARCHAR(64) NOT NULL,
 body MEDIUMTEXT NOT NULL,
 kind VARCHAR(16) NOT NULL DEFAULT 'chat',
 status VARCHAR(16) NOT NULL DEFAULT 'ok',
 session_ref VARCHAR(128) NULL,
 duration_ms INT UNSIGNED NULL,
 archive_day DATE NOT NULL,
 created_at DATETIME NOT NULL,
 INDEX by_room (room, id),
 INDEX by_day (archive_day, id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
