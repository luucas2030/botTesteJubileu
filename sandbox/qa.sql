\set ON_ERROR_STOP on

DO $$
DECLARE
    primeiro bigint;
    outro_produto bigint;
    venda bigint;
    inicio date;
    hoje date;
BEGIN
    SELECT p.inicio, p.hoje INTO STRICT inicio, hoje FROM somma_sandbox.periodo p;
    IF (SELECT count(*) FROM somma_sandbox.clientes) <> 50 OR
       (SELECT count(DISTINCT segmento) FROM somma_sandbox.clientes) <> 10 THEN
        RAISE EXCEPTION 'Esperados 50 negócios próprios de 10 segmentos';
    END IF;
    IF EXISTS (
        SELECT 1 FROM somma_sandbox.resultado
        WHERE margem_operacional_pct IS DISTINCT FROM 22.00
    ) OR (SELECT count(*) FROM somma_sandbox.resultado) <> 50 THEN
        RAISE EXCEPTION 'Margem operacional divergente';
    END IF;
    IF EXISTS (
        SELECT 1 FROM somma.operations
        WHERE state = 'confirmed' AND operation_date NOT BETWEEN inicio AND hoje
    ) THEN
        RAISE EXCEPTION 'Operação fora da janela de três meses';
    END IF;
    IF EXISTS (
        SELECT 1 FROM somma_sandbox.clientes c
        WHERE (SELECT count(*) FROM somma.payments p
               WHERE p.business_id = c.business_id AND p.state = 'settled'
                 AND p.reference = 'boleto-fictício') < 5
           OR (SELECT count(*) FROM somma_sandbox.estoque e
               WHERE e.business_id = c.business_id AND e.quantidade_micros > 0) < 5
           OR (SELECT count(*) FROM somma_sandbox.estoque e
               WHERE e.business_id = c.business_id AND e.quantidade_micros < 0) < 5
           OR NOT EXISTS (
               SELECT 1 FROM somma.operation_items i
               JOIN somma.operations o ON (o.business_id, o.id) = (i.business_id, i.operation_id)
               WHERE i.business_id = c.business_id AND o.kind = 'sale'
               GROUP BY i.product_id HAVING count(DISTINCT i.unit_price_cents) >= 5
           )
    ) THEN
        RAISE EXCEPTION 'Cobertura insuficiente de estoque, boletos ou preços';
    END IF;
    IF EXISTS (
        SELECT 1
        FROM (SELECT business_id, product_id,
                     sum(quantidade_micros) OVER (
                         PARTITION BY business_id, product_id
                         ORDER BY data, (quantidade_micros > 0) DESC, operation_id
                         ROWS UNBOUNDED PRECEDING
                     ) AS saldo FROM somma_sandbox.estoque) e
        WHERE saldo < 0
    ) THEN
        RAISE EXCEPTION 'Encontrado saldo de estoque negativo';
    END IF;
    IF EXISTS (
        SELECT 1 FROM somma.operations o
        LEFT JOIN somma.operation_items i ON (i.business_id, i.operation_id) = (o.business_id, o.id)
        WHERE o.kind IN ('purchase', 'sale') AND o.state = 'confirmed'
        GROUP BY o.id HAVING sum(i.total_cents) IS DISTINCT FROM o.total_cents
    ) OR EXISTS (
        SELECT 1 FROM somma.operations o
        LEFT JOIN somma.payments p ON (p.business_id, p.operation_id) = (o.business_id, o.id)
        WHERE o.state = 'confirmed'
        GROUP BY o.id HAVING sum(p.expected_cents) IS DISTINCT FROM o.total_cents
    ) THEN
        RAISE EXCEPTION 'Total dos itens ou dos pagamentos não fecha com o lançamento';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM somma.open_payments) OR
       NOT EXISTS (SELECT 1 FROM somma.cash_movements WHERE signed_cents > 0) OR
       NOT EXISTS (SELECT 1 FROM somma.cash_movements WHERE signed_cents < 0) THEN
        RAISE EXCEPTION 'Cenários de caixa incompletos';
    END IF;

    SELECT business_id, id INTO primeiro, venda FROM somma.operations WHERE kind = 'sale' LIMIT 1;
    SELECT id INTO outro_produto FROM somma.products WHERE business_id <> primeiro LIMIT 1;
    BEGIN
        INSERT INTO somma.operation_items VALUES
            (primeiro, venda, 99, outro_produto, 'vínculo inválido', 1000000, 100, 0, 100);
        RAISE EXCEPTION 'Vínculo cruzado aceito incorretamente';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    BEGIN
        INSERT INTO somma.payments(business_id, operation_id, state, expected_cents)
        VALUES (primeiro, venda, 'settled', 100);
        RAISE EXCEPTION 'Pagamento sem baixa aceito incorretamente';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        INSERT INTO somma.messages(business_id, channel, account_key, conversation_key, event_key,
                                   sender_key, received_at, content_kind, contract_version)
        SELECT business_id, channel, account_key, conversation_key, event_key,
               sender_key, received_at, content_kind, contract_version
        FROM somma.messages WHERE business_id = primeiro LIMIT 1;
        RAISE EXCEPTION 'Evento duplicado aceito incorretamente';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
END $$;

WITH vendas_diarias AS (
    SELECT business_id, operation_date, count(*) AS vendas
    FROM somma.operations WHERE kind = 'sale' AND state = 'confirmed'
    GROUP BY business_id, operation_date
), calendario AS (
    SELECT p.inicio + g AS dia
    FROM somma_sandbox.periodo p CROSS JOIN LATERAL generate_series(0, p.hoje - p.inicio) g
)
SELECT count(*) FILTER (WHERE coalesce(v.vendas, 0) = 0) AS dias_empresa_sem_vendas,
       count(*) FILTER (WHERE v.vendas BETWEEN 1 AND 3) AS dias_empresa_fracos,
       count(*) FILTER (WHERE v.vendas >= 50) AS dias_empresa_de_pico,
       max(v.vendas) AS maior_pico,
       sum(v.vendas) AS vendas
FROM somma_sandbox.clientes c CROSS JOIN calendario d
LEFT JOIN vendas_diarias v ON (v.business_id, v.operation_date) = (c.business_id, d.dia);

SELECT kind, count(*) AS operacoes FROM somma.operations WHERE state = 'confirmed' GROUP BY kind ORDER BY kind;
SELECT count(*) AS boletos_pagos FROM somma.payments WHERE state = 'settled' AND reference = 'boleto-fictício';
SELECT count(*) FILTER (WHERE quantidade_micros > 0) AS entradas,
       count(*) FILTER (WHERE quantidade_micros < 0) AS saidas FROM somma_sandbox.estoque;
SELECT min(margem_operacional_pct) AS margem_minima, max(margem_operacional_pct) AS margem_maxima
FROM somma_sandbox.resultado;
