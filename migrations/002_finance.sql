CREATE TABLE businesses (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    currency TEXT NOT NULL CHECK (currency GLOB '[A-Z][A-Z][A-Z]'),
    timezone TEXT NOT NULL
) STRICT;

CREATE TABLE channel_accounts (
    business_id INTEGER NOT NULL REFERENCES businesses(id),
    channel TEXT NOT NULL CHECK (channel IN ('telegram', 'whatsapp', 'manual')),
    account_key TEXT NOT NULL CHECK (length(account_key) > 0),
    PRIMARY KEY (business_id, channel, account_key)
) STRICT;

CREATE TABLE messages (
    business_id INTEGER NOT NULL,
    id INTEGER PRIMARY KEY,
    channel TEXT NOT NULL,
    account_key TEXT NOT NULL,
    conversation_key TEXT NOT NULL CHECK (length(conversation_key) > 0),
    event_key TEXT NOT NULL CHECK (length(event_key) > 0),
    sender_key TEXT NOT NULL CHECK (length(sender_key) > 0),
    received_at TEXT NOT NULL,
    content_kind TEXT NOT NULL CHECK (content_kind IN ('text', 'audio', 'image', 'document')),
    contract_version INTEGER NOT NULL CHECK (contract_version > 0),
    FOREIGN KEY (business_id, channel, account_key) REFERENCES channel_accounts,
    UNIQUE (business_id, id),
    UNIQUE (business_id, channel, account_key, conversation_key, event_key)
) STRICT;

CREATE TABLE categories (
    business_id INTEGER NOT NULL REFERENCES businesses(id),
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    UNIQUE (business_id, id),
    UNIQUE (business_id, name)
) STRICT;

CREATE TABLE products (
    business_id INTEGER NOT NULL REFERENCES businesses(id),
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    UNIQUE (business_id, id)
) STRICT;

CREATE TABLE product_aliases (
    business_id INTEGER NOT NULL,
    alias_key TEXT NOT NULL CHECK (length(trim(alias_key)) > 0),
    product_id INTEGER NOT NULL,
    PRIMARY KEY (business_id, alias_key, product_id),
    FOREIGN KEY (business_id, product_id) REFERENCES products(business_id, id)
) STRICT;

CREATE TABLE operations (
    business_id INTEGER NOT NULL,
    id INTEGER PRIMARY KEY,
    source_message_id INTEGER NOT NULL,
    line_number INTEGER NOT NULL CHECK (line_number >= 0),
    kind TEXT NOT NULL CHECK (kind IN ('purchase', 'sale', 'expense')),
    state TEXT NOT NULL CHECK (state IN ('pending', 'confirmed', 'cancelled')),
    operation_date TEXT NOT NULL,
    category_id INTEGER,
    description TEXT NOT NULL CHECK (length(trim(description)) > 0),
    currency TEXT NOT NULL CHECK (currency GLOB '[A-Z][A-Z][A-Z]'),
    total_cents INTEGER NOT NULL CHECK (total_cents > 0),
    cost_of_goods_cents INTEGER CHECK (cost_of_goods_cents IS NULL OR (kind = 'sale' AND cost_of_goods_cents >= 0)),
    FOREIGN KEY (business_id, source_message_id) REFERENCES messages(business_id, id),
    FOREIGN KEY (business_id, category_id) REFERENCES categories(business_id, id),
    UNIQUE (business_id, id),
    UNIQUE (business_id, source_message_id, line_number)
) STRICT;

CREATE TABLE operation_items (
    business_id INTEGER NOT NULL,
    operation_id INTEGER NOT NULL,
    line_number INTEGER NOT NULL CHECK (line_number >= 0),
    product_id INTEGER,
    description TEXT NOT NULL CHECK (length(trim(description)) > 0),
    quantity_micros INTEGER NOT NULL CHECK (quantity_micros > 0),
    unit_price_cents INTEGER NOT NULL CHECK (unit_price_cents >= 0),
    discount_cents INTEGER NOT NULL CHECK (discount_cents >= 0),
    total_cents INTEGER NOT NULL CHECK (total_cents >= 0),
    PRIMARY KEY (business_id, operation_id, line_number),
    FOREIGN KEY (business_id, operation_id) REFERENCES operations(business_id, id),
    FOREIGN KEY (business_id, product_id) REFERENCES products(business_id, id)
) STRICT;

CREATE TABLE payments (
    business_id INTEGER NOT NULL,
    id INTEGER PRIMARY KEY,
    operation_id INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('expected', 'settled', 'cancelled')),
    expected_cents INTEGER NOT NULL CHECK (expected_cents > 0),
    due_on TEXT,
    settled_cents INTEGER CHECK (settled_cents > 0),
    settled_on TEXT,
    reference TEXT,
    FOREIGN KEY (business_id, operation_id) REFERENCES operations(business_id, id),
    CHECK (
        (state = 'settled' AND settled_cents IS NOT NULL AND settled_on IS NOT NULL)
        OR (state <> 'settled' AND settled_cents IS NULL AND settled_on IS NULL)
    )
) STRICT;

CREATE TABLE documents (
    business_id INTEGER NOT NULL,
    id INTEGER PRIMARY KEY,
    source_message_id INTEGER NOT NULL,
    operation_id INTEGER,
    kind TEXT NOT NULL CHECK (kind IN ('invoice', 'receipt', 'boleto', 'pix', 'other')),
    origin_key TEXT NOT NULL CHECK (length(origin_key) > 0),
    fiscal_key TEXT,
    FOREIGN KEY (business_id, source_message_id) REFERENCES messages(business_id, id),
    FOREIGN KEY (business_id, operation_id) REFERENCES operations(business_id, id),
    UNIQUE (business_id, source_message_id, origin_key)
) STRICT;

CREATE TABLE operation_history (
    business_id INTEGER NOT NULL,
    operation_id INTEGER NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    event TEXT NOT NULL CHECK (event IN ('created', 'corrected', 'cancelled')),
    actor_key TEXT NOT NULL,
    occurred_at TEXT NOT NULL,
    before_snapshot TEXT,
    after_snapshot TEXT,
    PRIMARY KEY (business_id, operation_id, revision),
    FOREIGN KEY (business_id, operation_id) REFERENCES operations(business_id, id)
) STRICT;

CREATE INDEX operations_by_date ON operations(business_id, state, operation_date);
CREATE INDEX payments_by_operation ON payments(business_id, operation_id);
CREATE INDEX payments_by_date ON payments(business_id, state, settled_on);
CREATE INDEX documents_by_operation ON documents(business_id, operation_id);

CREATE VIEW cash_movements AS
SELECT p.business_id, p.id AS payment_id, p.operation_id, o.currency,
       p.settled_on AS movement_date,
       CASE o.kind WHEN 'sale' THEN p.settled_cents ELSE -p.settled_cents END AS signed_cents
FROM payments AS p
JOIN operations AS o ON o.business_id = p.business_id AND o.id = p.operation_id
WHERE p.state = 'settled' AND o.state = 'confirmed';

CREATE VIEW open_payments AS
SELECT p.business_id, p.id AS payment_id, p.operation_id, o.currency, p.due_on,
       CASE o.kind WHEN 'sale' THEN 'in' ELSE 'out' END AS direction,
       p.expected_cents - COALESCE(p.settled_cents, 0) AS outstanding_cents
FROM payments AS p
JOIN operations AS o ON o.business_id = p.business_id AND o.id = p.operation_id
WHERE o.state = 'confirmed' AND p.state <> 'cancelled'
  AND p.expected_cents > COALESCE(p.settled_cents, 0);
