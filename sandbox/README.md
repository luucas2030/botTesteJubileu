# Sandbox Somma: 50 negócios fictícios

Há cinco empresas por segmento: churrascaria, padaria, pizzaria, cafeteria, hamburgueria, sorveteria, marmitaria, hortifruti, pet shop e papelaria. Cada empresa tem um cliente fictício do Somma, catálogo próprio e registros separados por `business_id`. Esses clientes não são credenciais de login.

O período é de três meses, incluindo o dia da geração no fuso de São Paulo. A amostra alterna dias sem venda, dias fracos, fins de semana cheios e picos. O mesmo produto tem preços diferentes ao longo do período. Há reposições de estoque, consumo dos insumos conforme a ficha técnica, boletos pagos e vendas pagas, parceladas ou a receber. A churrascaria inclui costelas Angus e Minga, vazio, coraçãozinho, fritura, arroz, maionese e massa, com seus respectivos ingredientes.

A margem operacional de 22% é **simulada**: o gerador ajusta as despesas ao faturamento e ao custo das mercadorias vendidas (CMV). Compras que permanecem em estoque não entram no CMV. Margem operacional também não representa saldo de caixa: vendas a receber compõem a receita, mas ainda não geraram entrada efetiva.

## Gerar e testar

Na raiz do bot, com Docker disponível:

```sh
QA_CLIENTES=50 QA_THREADS=8 QA_SEGUNDOS=20 sh sandbox/executar-qa.sh
```

O script usa um PostgreSQL 17 descartável, sem porta publicada, e cria `data/somma-sandbox-50-negocios.dump`. Ele gera e restaura o backup, verifica datas, totais, margem, estoque e rejeição de registros inválidos. O `pgbench` mistura relatório de caixa com recebimento concorrente de eventos, inclusive reentregas. Os registros gerados pela carga ficam fora do backup de exemplo.

## Inspecionar

Restaure em um banco PostgreSQL **vazio** da máquina de testes e conecte o DBeaver ou o pgAdmin a esse banco:

```sh
createdb somma_sandbox
pg_restore --exit-on-error --no-owner --no-acl -d somma_sandbox data/somma-sandbox-50-negocios.dump
psql -d somma_sandbox -v ON_ERROR_STOP=1 -f sandbox/qa.sql
```

Comece por `somma_sandbox.clientes`, `somma_sandbox.resultado`, `somma_sandbox.fichas_tecnicas` e `somma_sandbox.saldo_estoque`. Compare `somma.cash_movements` com `somma.open_payments` para separar o caixa efetivo dos valores a receber. As fichas técnicas e o estoque deste exemplo pertencem ao sandbox; o script não é uma migração do Supabase hospedado.

No projeto de testes Somma, a carga está no [seed do Supabase](../supabase/seeds/churrascaria-e-negocios.sql). Ela é incluída explicitamente com `supabase db push --remote --include-seed --skip-vault`; o `db push` sem `--include-seed` publica apenas as migrações. O seed espera um destino em que o esquema `somma_sandbox` ainda não existe.

Para ver quanto o preço de cada prato variou na primeira churrascaria:

```sql
SELECT i.description AS prato, min(i.unit_price_cents) AS minimo_centavos,
       max(i.unit_price_cents) AS maximo_centavos,
       count(DISTINCT i.unit_price_cents) AS precos_distintos
FROM somma.operation_items i
JOIN somma.operations o ON (o.business_id, o.id) = (i.business_id, i.operation_id)
JOIN somma_sandbox.clientes c ON c.business_id = i.business_id
WHERE c.cliente_id = 1 AND o.kind = 'sale' AND o.state = 'confirmed'
GROUP BY i.description
ORDER BY i.description;
```
