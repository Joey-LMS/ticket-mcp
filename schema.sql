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
