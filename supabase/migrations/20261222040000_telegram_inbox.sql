CREATE TABLE somma.telegram_inbox (
    bot_id bigint NOT NULL,
    chat_id bigint NOT NULL,
    update_id bigint NOT NULL,
    kind text NOT NULL CHECK (kind IN ('message', 'edited_message', 'callback_query')),
    payload jsonb NOT NULL CHECK (jsonb_typeof(payload) = 'object'),
    received_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (bot_id, chat_id, update_id)
);

REVOKE ALL ON somma.telegram_inbox FROM PUBLIC, anon, authenticated, service_role;
GRANT SELECT, INSERT ON somma.telegram_inbox TO somma_bot;
