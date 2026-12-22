\set ON_ERROR_STOP on
BEGIN;

CREATE SCHEMA somma_sandbox;
REVOKE ALL ON SCHEMA somma_sandbox FROM PUBLIC;

CREATE TABLE somma_sandbox.clientes (
    cliente_id integer PRIMARY KEY,
    business_id bigint NOT NULL UNIQUE REFERENCES somma.businesses(id),
    nome text NOT NULL,
    segmento text NOT NULL
);

CREATE TABLE somma_sandbox.estoque (
    business_id bigint NOT NULL,
    operation_id bigint NOT NULL,
    product_id bigint NOT NULL,
    data date NOT NULL,
    quantidade_micros bigint NOT NULL CHECK (quantidade_micros <> 0),
    PRIMARY KEY (business_id, operation_id, product_id),
    FOREIGN KEY (business_id, operation_id) REFERENCES somma.operations(business_id, id),
    FOREIGN KEY (business_id, product_id) REFERENCES somma.products(business_id, id)
);

CREATE TABLE somma_sandbox.fichas_tecnicas (
    business_id bigint NOT NULL,
    produto_final_id bigint NOT NULL,
    insumo_id bigint NOT NULL,
    unidade text NOT NULL CHECK (unidade IN ('kg', 'L', 'un')),
    consumo_micros bigint NOT NULL CHECK (consumo_micros > 0),
    custo_insumo_centavos bigint NOT NULL CHECK (custo_insumo_centavos > 0),
    PRIMARY KEY (business_id, produto_final_id, insumo_id),
    FOREIGN KEY (business_id, produto_final_id) REFERENCES somma.products(business_id, id),
    FOREIGN KEY (business_id, insumo_id) REFERENCES somma.products(business_id, id)
);

CREATE VIEW somma_sandbox.saldo_estoque AS
SELECT e.business_id, e.product_id, p.name AS insumo, sum(e.quantidade_micros) AS saldo_micros
FROM somma_sandbox.estoque e
JOIN somma.products p ON (p.business_id, p.id) = (e.business_id, e.product_id)
GROUP BY e.business_id, e.product_id, p.name;

CREATE VIEW somma_sandbox.resultado AS
SELECT c.cliente_id, c.nome, c.segmento,
       sum(o.total_cents) FILTER (WHERE o.kind = 'sale') AS receita_centavos,
       sum(o.cost_of_goods_cents) FILTER (WHERE o.kind = 'sale') AS cmv_centavos,
       sum(o.total_cents) FILTER (WHERE o.kind = 'expense') AS despesas_centavos,
       round(100 * (
           sum(o.total_cents - o.cost_of_goods_cents) FILTER (WHERE o.kind = 'sale')
           - sum(o.total_cents) FILTER (WHERE o.kind = 'expense')
       ) / nullif(sum(o.total_cents) FILTER (WHERE o.kind = 'sale'), 0), 2) AS margem_operacional_pct
FROM somma_sandbox.clientes c
JOIN somma.operations o ON o.business_id = c.business_id AND o.state = 'confirmed'
GROUP BY c.cliente_id, c.nome, c.segmento;

CREATE TABLE somma_sandbox.periodo AS
SELECT hoje, (hoje - interval '3 months')::date AS inicio
FROM (SELECT (current_timestamp AT TIME ZONE 'America/Sao_Paulo')::date AS hoje) j;

CREATE TEMP TABLE janela ON COMMIT DROP AS TABLE somma_sandbox.periodo;

CREATE TEMP TABLE segmentos (id integer PRIMARY KEY, nome text NOT NULL) ON COMMIT DROP;
INSERT INTO segmentos VALUES
    (1,'Churrascaria'), (2,'Padaria'), (3,'Pizzaria'), (4,'Cafeteria'),
    (5,'Hamburgueria'), (6,'Sorveteria'), (7,'Marmitaria'), (8,'Hortifruti'),
    (9,'Pet shop'), (10,'Papelaria');

-- Fichas: produto final, insumo, unidade, custo da unidade em centavos, consumo em milionésimos.
CREATE TEMP TABLE receitas (
    segmento integer, produto text, insumo text, unidade text, custo bigint, consumo bigint
) ON COMMIT DROP;
INSERT INTO receitas VALUES
    (1,'Costela Angus assada','Costela Angus','kg',4800,420000),
    (1,'Costela Minga assada','Costela Minga','kg',3400,450000),
    (1,'Vazio assado','Vazio','kg',3900,360000),
    (1,'Espetinho de coraçãozinho','Coraçãozinho','kg',2400,150000),
    (1,'Polenta frita','Farinha de milho','kg',650,190000),
    (1,'Polenta frita','Óleo de cozinha','L',900,55000),
    (1,'Pote de arroz','Arroz','kg',650,180000),
    (1,'Pote de maionese','Batata','kg',550,280000),
    (1,'Pote de maionese','Maionese','kg',1650,80000),
    (1,'Pote de maionese','Ovo','un',80,1000000),
    (1,'Pote de massa','Massa','kg',850,180000),
    (1,'Pote de massa','Azeite','L',4200,20000),
    (2,'Pão francês (6 un.)','Farinha de trigo','kg',530,290000),
    (2,'Pão francês (6 un.)','Fermento','kg',3300,6000),
    (2,'Bolo de laranja (fatia)','Farinha de trigo','kg',530,110000),
    (2,'Bolo de laranja (fatia)','Laranja','kg',500,130000),
    (2,'Bolo de laranja (fatia)','Ovo','un',80,1000000),
    (2,'Pão de queijo (6 un.)','Polvilho','kg',950,230000),
    (2,'Pão de queijo (6 un.)','Queijo minas','kg',3800,140000),
    (3,'Pizza de muçarela','Farinha de trigo','kg',530,320000),
    (3,'Pizza de muçarela','Muçarela','kg',3400,290000),
    (3,'Pizza de muçarela','Molho de tomate','kg',860,150000),
    (3,'Pizza calabresa','Farinha de trigo','kg',530,320000),
    (3,'Pizza calabresa','Calabresa','kg',2900,290000),
    (3,'Pizza calabresa','Molho de tomate','kg',860,150000),
    (3,'Esfiha de queijo','Farinha de trigo','kg',530,85000),
    (3,'Esfiha de queijo','Muçarela','kg',3400,90000),
    (4,'Espresso','Café em grãos','kg',6600,18000),
    (4,'Cappuccino','Café em grãos','kg',6600,18000),
    (4,'Cappuccino','Leite','L',570,200000),
    (4,'Chocolate quente','Leite','L',570,240000),
    (4,'Chocolate quente','Chocolate em pó','kg',4200,40000),
    (5,'X-salada','Pão brioche','un',240,1000000),
    (5,'X-salada','Carne moída','kg',2700,160000),
    (5,'X-salada','Queijo prato','kg',3900,42000),
    (5,'Hambúrguer duplo','Pão brioche','un',240,1000000),
    (5,'Hambúrguer duplo','Carne moída','kg',2700,320000),
    (5,'Batata frita','Batata','kg',550,360000),
    (5,'Batata frita','Óleo de cozinha','L',900,62000),
    (6,'Pote de morango','Sorvete de morango','kg',2300,360000),
    (6,'Pote de chocolate','Sorvete de chocolate','kg',2400,360000),
    (6,'Casquinha mista','Sorvete de morango','kg',2300,70000),
    (6,'Casquinha mista','Sorvete de chocolate','kg',2400,70000),
    (6,'Casquinha mista','Casquinha vazia','un',58,1000000),
    (7,'Marmita de frango','Frango','kg',1730,200000),
    (7,'Marmita de frango','Arroz','kg',650,130000),
    (7,'Marmita de frango','Feijão','kg',840,115000),
    (7,'Marmita de carne','Carne bovina','kg',3340,210000),
    (7,'Marmita de carne','Arroz','kg',650,135000),
    (7,'Marmita vegetariana','Lentilha','kg',1200,150000),
    (7,'Marmita vegetariana','Abóbora','kg',600,210000),
    (8,'Cesta de frutas','Banana','kg',550,1000000),
    (8,'Cesta de frutas','Maçã','kg',750,900000),
    (8,'Cesta de frutas','Laranja','kg',500,900000),
    (8,'Bandeja de maçã','Maçã','kg',750,650000),
    (8,'Kit sopa','Batata','kg',550,500000),
    (8,'Kit sopa','Cenoura','kg',480,500000),
    (8,'Kit sopa','Abóbora','kg',600,600000),
    (9,'Ração para cães (1 kg)','Ração para cães a granel','kg',1250,1000000),
    (9,'Ração para gatos (1 kg)','Ração para gatos a granel','kg',1670,1000000),
    (9,'Kit higiene felina','Saco de areia sanitária','un',1290,1000000),
    (9,'Kit higiene felina','Pá sanitária','un',630,1000000),
    (10,'Kit escolar','Caderno pautado','un',710,1000000),
    (10,'Kit escolar','Lápis grafite','un',80,3000000),
    (10,'Kit escolar','Borracha','un',100,1000000),
    (10,'Kit desenho','Bloco de desenho','un',620,1000000),
    (10,'Kit desenho','Lápis de cor (caixa)','un',820,1000000),
    (10,'Pacote de lápis (6 un.)','Lápis grafite','un',80,6000000);

WITH novos AS (
    INSERT INTO somma.businesses(name, currency, timezone)
    SELECT format('%s Exemplo %s', s.nome, n), 'BRL', 'America/Sao_Paulo'
    FROM segmentos s CROSS JOIN generate_series(1, 5) n
    RETURNING id, name
)
INSERT INTO somma_sandbox.clientes
SELECT row_number() OVER (ORDER BY s.id, b.name), b.id, b.name, s.nome
FROM novos b JOIN segmentos s ON b.name LIKE s.nome || ' Exemplo %';

CREATE TEMP TABLE negocios ON COMMIT DROP AS
SELECT c.*, s.id AS segmento_id FROM somma_sandbox.clientes c JOIN segmentos s ON s.nome = c.segmento;

INSERT INTO somma.channel_accounts
SELECT business_id, 'manual', 'sandbox' FROM negocios;

INSERT INTO somma.products(business_id, name)
SELECT n.business_id, nomes.nome
FROM negocios n
JOIN (
    SELECT segmento, produto AS nome FROM receitas
    UNION
    SELECT segmento, insumo FROM receitas
) nomes ON nomes.segmento = n.segmento_id;

INSERT INTO somma_sandbox.fichas_tecnicas
SELECT n.business_id, p.id, i.id, r.unidade, r.consumo, r.custo
FROM negocios n JOIN receitas r ON r.segmento = n.segmento_id
JOIN somma.products p ON (p.business_id, p.name) = (n.business_id, r.produto)
JOIN somma.products i ON (i.business_id, i.name) = (n.business_id, r.insumo);

CREATE TEMP TABLE cardapio ON COMMIT DROP AS
SELECT n.business_id, p.id AS product_id, p.name,
       sum(round(f.consumo_micros::numeric * f.custo_insumo_centavos / 1000000))::bigint AS custo_unitario,
       row_number() OVER (PARTITION BY n.business_id ORDER BY p.name) - 1 AS posicao,
       count(*) OVER (PARTITION BY n.business_id) AS opcoes
FROM negocios n
JOIN somma_sandbox.fichas_tecnicas f USING (business_id)
JOIN somma.products p ON (p.business_id, p.id) = (f.business_id, f.produto_final_id)
GROUP BY n.business_id, p.id, p.name;

CREATE TEMP TABLE venda_itens ON COMMIT DROP AS
WITH dias AS (
    SELECT n.business_id, n.cliente_id, j.inicio + d AS data, d,
           CASE
               WHEN (d + n.cliente_id) % 13 = 0 THEN 0
               WHEN (d + n.cliente_id) % 17 = 0 THEN 50 + (n.cliente_id % 15)
               WHEN extract(isodow FROM j.inicio + d) IN (5, 6) THEN 10 + (d % 13)
               WHEN (d + n.cliente_id) % 5 = 0 THEN 1 + (d % 3)
               ELSE 4 + ((d + n.cliente_id) % 5)
           END AS pedidos
    FROM negocios n CROSS JOIN janela j CROSS JOIN LATERAL generate_series(0, j.hoje - j.inicio) d
)
SELECT d.business_id, d.data, (d.d / 7) AS lote, pedido,
       format('venda-%s-%s', d.data, pedido) AS evento, linha,
       c.product_id, c.name AS produto, c.custo_unitario,
       (1 + (d.d + pedido + linha) % 3)::bigint AS unidades,
       (round(c.custo_unitario * 1.75) + ((d.d + pedido * 3 + d.cliente_id) % 7) * 50)::bigint AS preco
FROM dias d
CROSS JOIN LATERAL generate_series(1, d.pedidos) pedido
CROSS JOIN generate_series(0, 1) linha
JOIN cardapio c ON c.business_id = d.business_id
    AND c.posicao = (d.d + pedido + linha) % c.opcoes;

CREATE TEMP TABLE compras ON COMMIT DROP AS
SELECT v.business_id, v.lote, f.insumo_id, max(f.unidade) AS unidade,
       max(f.custo_insumo_centavos) AS custo,
       -- Compra em unidades inteiras com uma unidade de reserva por insumo.
       (ceil(sum(f.consumo_micros * v.unidades) / 1000000) + 1)::bigint AS unidades
FROM venda_itens v
JOIN somma_sandbox.fichas_tecnicas f
    ON (f.business_id, f.produto_final_id) = (v.business_id, v.product_id)
GROUP BY v.business_id, v.lote, f.insumo_id;

CREATE TEMP TABLE eventos ON COMMIT DROP AS
SELECT business_id, evento, data, 'sale'::text AS tipo,
       sum(unidades * preco)::bigint AS total, sum(unidades * custo_unitario)::bigint AS cmv
FROM venda_itens GROUP BY business_id, evento, data
UNION ALL
SELECT c.business_id, 'compra-' || c.lote, j.inicio + c.lote * 7,
       'purchase', sum(c.unidades * c.custo)::bigint, NULL
FROM compras c CROSS JOIN janela j GROUP BY c.business_id, c.lote, j.inicio
UNION ALL
SELECT business_id, 'despesa-' || periodo, max(data), 'expense',
       (round(sum(unidades * preco) * 0.78) - sum(unidades * custo_unitario))::bigint, NULL
FROM (
    SELECT v.*, width_bucket(v.data - j.inicio, 0, j.hoje - j.inicio + 1, 3) AS periodo
    FROM venda_itens v CROSS JOIN janela j
) v
GROUP BY business_id, periodo;

INSERT INTO somma.messages(business_id, channel, account_key, conversation_key, event_key,
                           sender_key, received_at, content_kind, contract_version)
SELECT business_id, 'manual', 'sandbox', 'empresa-' || business_id, evento,
       'cliente-sandbox-' || business_id, data || 'T12:00:00-03:00',
       CASE WHEN tipo = 'sale' THEN 'text'
            WHEN total % 2 = 0 THEN 'document' ELSE 'image' END, 1
FROM eventos;

INSERT INTO somma.operations(business_id, source_message_id, line_number, kind, state,
                             operation_date, description, currency, total_cents, cost_of_goods_cents)
SELECT e.business_id, m.id, 0, e.tipo, 'confirmed', e.data,
       CASE e.tipo WHEN 'sale' THEN 'Venda de balcão'
                   WHEN 'purchase' THEN 'Reposição de estoque'
                   ELSE 'Despesas operacionais do período' END,
       'BRL', e.total, e.cmv
FROM eventos e JOIN somma.messages m
    ON (m.business_id, m.channel, m.account_key, m.event_key) = (e.business_id, 'manual', 'sandbox', e.evento);

CREATE TEMP TABLE operacoes ON COMMIT DROP AS
SELECT o.*, m.event_key AS evento
FROM somma.operations o JOIN somma.messages m ON (m.business_id, m.id) = (o.business_id, o.source_message_id)
JOIN negocios n ON n.business_id = o.business_id;

INSERT INTO somma.operation_items
SELECT v.business_id, o.id, v.linha, v.product_id, v.produto,
       v.unidades * 1000000, v.preco, 0, v.unidades * v.preco
FROM venda_itens v JOIN operacoes o ON (o.business_id, o.evento) = (v.business_id, v.evento)
UNION ALL
SELECT c.business_id, o.id, row_number() OVER (PARTITION BY o.id ORDER BY c.insumo_id) - 1,
       c.insumo_id, p.name || ' (' || c.unidade || ')', c.unidades * 1000000, c.custo, 0, c.unidades * c.custo
FROM compras c JOIN operacoes o ON (o.business_id, o.evento) = (c.business_id, 'compra-' || c.lote)
JOIN somma.products p ON (p.business_id, p.id) = (c.business_id, c.insumo_id);

INSERT INTO somma_sandbox.estoque
SELECT o.business_id, o.id, c.insumo_id, o.operation_date, c.unidades * 1000000
FROM compras c JOIN operacoes o ON (o.business_id, o.evento) = (c.business_id, 'compra-' || c.lote)
UNION ALL
SELECT o.business_id, o.id, f.insumo_id, o.operation_date, -sum(f.consumo_micros * v.unidades)
FROM venda_itens v JOIN operacoes o ON (o.business_id, o.evento) = (v.business_id, v.evento)
JOIN somma_sandbox.fichas_tecnicas f
    ON (f.business_id, f.produto_final_id) = (v.business_id, v.product_id)
GROUP BY o.business_id, o.id, f.insumo_id, o.operation_date;

-- Vendas incluem pagamentos integrais, parciais (em duas parcelas) e valores em aberto.
INSERT INTO somma.payments(business_id, operation_id, state, expected_cents, due_on,
                           settled_cents, settled_on, reference)
SELECT o.business_id, o.id, 'settled',
       CASE WHEN o.kind = 'sale' AND o.id % 7 = 0 THEN o.total_cents / 2 ELSE o.total_cents END,
       CASE WHEN o.kind = 'purchase' THEN o.operation_date + 5 ELSE o.operation_date END,
       CASE WHEN o.kind = 'sale' AND o.id % 7 = 0 THEN o.total_cents / 2 ELSE o.total_cents END,
       CASE WHEN o.kind = 'purchase' THEN least(o.operation_date + 3, j.hoje) ELSE o.operation_date END,
       CASE WHEN o.kind = 'sale' THEN CASE WHEN o.id % 2 = 0 THEN 'pix-fictício' ELSE 'cartão-fictício' END
            ELSE 'boleto-fictício' END
FROM operacoes o CROSS JOIN janela j
WHERE o.kind <> 'sale' OR o.id % 11 <> 0
UNION ALL
SELECT o.business_id, o.id, 'expected',
       CASE WHEN o.id % 11 = 0 THEN o.total_cents ELSE o.total_cents - o.total_cents / 2 END,
       o.operation_date + 30, NULL, NULL, 'parcela-fictícia'
FROM operacoes o WHERE o.kind = 'sale' AND (o.id % 7 = 0 OR o.id % 11 = 0);

INSERT INTO somma.documents(business_id, source_message_id, operation_id, kind, origin_key)
SELECT business_id, source_message_id, id,
       CASE WHEN kind <> 'sale' THEN 'boleto'
            WHEN id % 2 = 0 THEN 'pix' ELSE 'receipt' END,
       'documento-fictício-' || id
FROM operacoes;

INSERT INTO somma.operation_history(business_id, operation_id, revision, event, actor_key, occurred_at)
SELECT business_id, id, 1, 'created', 'sandbox', operation_date || 'T12:00:00-03:00'
FROM operacoes;

COMMIT;
