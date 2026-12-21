# CAIXA TR3S — M1.02: estrutura de dados

**Estado:** em revisão · **Responsável:** desenvolvimento técnico. Implementação Rust com SQLite embutido. Não requer Docker, Supabase ou serviço separado.

## Banco

A [migração `002_finance.sql`](../migrations/002_finance.sql) é executada em uma transação ao abrir o cofre. O bot continua usando `expenses` e `test_access` no fluxo atual. Nenhuma linha legada é convertida automaticamente em compra, venda ou pagamento. O binário requer SQLite embutido pelo menos `3.51.3` por causa da [correção de integridade WAL](https://sqlite.org/wal.html#the_wal_reset_bug). As conexões preservam WAL e habilitam as chaves estrangeiras.

| Tabelas | O que guardam |
|---|---|
| `businesses`, `channel_accounts` | Identidade do negócio e contas de canal vinculadas explicitamente. Negócio não é o ID do chat. |
| `messages`, `documents` | Origem por conta, conversa, evento, remetente e horário; metadados de nota, boleto e comprovante. A migração não cria coluna para binários de mídia. |
| `categories`, `products`, `product_aliases` | Categorias distintas de produtos. Um alias pode ter mais de um candidato; a escolha e a normalização ainda pertencem ao MIC. |
| `operations`, `operation_items` | Compra, venda ou despesa, data contábil, moeda e itens. O CMV é um campo opcional da venda; não se presume pela data nem pelo valor da compra. |
| `payments` | Valor esperado, vencimento e valor/data efetivos, separados da operação. Uma operação pode ter vários pagamentos. |
| `operation_history` | Criação auditada e estrutura para revisões/cancelamentos. A API de correção fica para M1.09. |
| `cash_movements`, `open_payments` | Visões SQL calculadas: caixa efetivo com valor positivo para entrada e negativo para saída, e saldo previsto que ainda falta pagar/receber em operações confirmadas. Não armazenam cópias dos totais. |

## Contrato interno v1

[`FinanceInput` → `FinanceResult`](../src/finance.rs) é a interface Rust para os adaptadores futuros. `Origin` deve ser montada a partir de um evento autenticado e de um vínculo de negócio conhecido pelo serviço. `Store::record_finance` grava a mensagem, o lote, os itens, pagamentos, documentos e a criação no histórico em uma transação. O retorno inclui IDs e o indicador de reentrega. A identidade da mensagem é a combinação negócio, canal, conta, conversa e evento; um reenvio retorna os IDs originais, sem substituir os valores. Correções e reconciliação entre canais exigirão operações próprias.

- Dinheiro em centavos inteiros; quantidade em milionésimos de unidade. A validação calcula os itens com inteiros (`i128`), arredonda ao centavo mais próximo e desconta o desconto informado. Quando há itens, a soma deve ser exatamente igual ao total da operação.
- Um boleto com `state=expected` não movimenta caixa. Só um pagamento com `state=settled`, valor e data efetivos entra nos cálculos de caixa. O valor esperado e o valor efetivo continuam separados para demonstrar, por exemplo, pagamento parcial.
- A data da operação é local; `received_at` é UTC. A confirmação financeira só ocorre após o `commit` retornar sucesso. Operações, pagamentos e documentos usam referências com o mesmo `business_id`.
- O Telegram continua usando a persistência anterior nesta etapa. M1.03 e M1.05 ligarão os adaptadores e a interpretação ao novo contrato. Não há dupla gravação nem dashboard.

## Abrir o banco

Gere uma base local, nova e exclusivamente fictícia:

```sh
cargo run --locked --example caixa_demo
```

Abra `data/caixa-tr3s-m1-02.sqlite3` no [DB Browser for SQLite](https://github.com/sqlitebrowser/sqlitebrowser/releases). O exemplo não sobrescreve arquivos e não entra no Git. Comece pelas tabelas `operations`, `operation_items` e `payments`. Uma consulta para ver os valores previstos e efetivos:

```sql
SELECT o.description, o.operation_date, o.total_cents,
       p.state, p.expected_cents, p.due_on, p.settled_cents, p.settled_on
FROM operations AS o
LEFT JOIN payments AS p
  ON p.business_id = o.business_id AND p.operation_id = o.id
WHERE o.business_id = 1
ORDER BY o.id, p.id;
```

Valores esperados no exemplo:

| Operação | Total | Pagamento efetivo |
|---|---:|---:|
| Compra de 20 perfumes | R$ 1.000,00 | Sem pagamento (boleto previsto) |
| Venda de três perfumes | R$ 240,00 | R$ 120,00 recebidos |
| Combustível | R$ 150,00 | R$ 150,00 pagos |

## Aceite técnico e sequência

`cargo test --locked --all-targets`: **8 testes passaram em Linux**, com SQLite embutido **3.55.0**, confirmado pelo executável da amostra. O [teste de integração](../tests/finance.rs) parte de uma base `v1`, verifica a atualização, preserva o gasto legado, rejeita vínculo com outro negócio e valor divergente, prova que uma falha reverte o evento inteiro e que a reentrega não duplica a operação.

Na amostra, os testes de integridade e de chaves estrangeiras passaram; a consulta por negócio, estado e período usou `operations_by_date` no `EXPLAIN QUERY PLAN`. A base de três operações ficou com **140 KiB**. Esse resultado não mede a latência do servidor nem o tamanho sob carga.

A instalação no Debian requer autorização, backup consistente e teste de restauração. O binário anterior rejeita um banco `v2`; voltar só o executável não funciona. Se houver gravações após a migração, reconciliá-las antes de restaurar uma cópia antiga. O avanço para M1.03 depende da revisão desta entrega.
