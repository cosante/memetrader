-- Latest known balance of every token account touched by an indexed
-- transaction (from pre/postTokenBalances). The holder table is rebuilt
-- from this when the RPC refuses a full token-program scan.
CREATE TABLE parabolic.token_accounts (
    account TEXT PRIMARY KEY,
    mint    TEXT NOT NULL,
    owner   TEXT NOT NULL,
    amount  BIGINT NOT NULL,
    slot    BIGINT NOT NULL
);
CREATE INDEX token_accounts_mint ON parabolic.token_accounts (mint);
