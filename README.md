# Bot do Projeto GASTOS

Primeira estrutura executável em Rust: Telegram por long polling, registro de gastos digitados com confirmação, armazenamento local SQLite e relatórios com gráficos exibidos no chat.

O [modelo de dados da Fase 1 do CAIXA TR3S](docs/fase-01-estrutura-dados.md) contém o esquema, o contrato de captação e uma base fictícia para consultar no SQLite.

## Configurar no Debian

Instale Rust estável e os pré-requisitos de compilação e fontes:

```sh
sudo apt install build-essential pkg-config libfontconfig1-dev fonts-dejavu-core ca-certificates
cargo build --release --locked
```

Execute a partir desta pasta. Configure o token do BotFather e o ID numérico do seu usuário do Telegram (somente esse usuário pode usar o bot em conversa privada):

```sh
export GASTOS_USER_ID=123456789
read -rsp 'Token do Telegram: ' TELOXIDE_TOKEN; export TELOXIDE_TOKEN; printf '\n'
./target/release/gastos-bot
```

`GASTOS_DB` é opcional; o padrão é `data/gastos.sqlite3`. Se o token estiver inscrito em um webhook, desative-o antes de iniciar o bot. O bot não abre porta de entrada. Mantenha o banco em diretório privado; o SQLite desta estrutura não cifra o arquivo por si só.

Para autorizar uma conta de teste, configure `GASTOS_TEST_INVITE=<validade Unix>:<código aleatório>` e envie `https://t.me/<usuario_do_bot>?start=<código>` somente ao convidado. O primeiro usuário que aceitar vincula a vaga de teste deste cofre. A validade limita o aceite do convite; a autorização depois de aceita fica no SQLite. Gastos e relatórios são filtrados pela conversa privada de cada conta.

## Usar no chat

1. Envie `/start`.
2. Toque em **Registrar gasto** e envie `42,90 | Mercado | Compra da semana`.
3. Confirme, corrija enviando uma nova entrada ou cancele. Apenas confirmações alimentam os relatórios.
4. Em **Gerar relatório**, selecione **Diário**, **Semanal**, **Mensal** ou **Anual**. O mensal abre com uma barra por dia; **Por semana** alterna o agrupamento. Alterne entre **Barras**, **Pizza** e **Barras contínuas** no próprio chat.
5. Use **Acumulado** para ver a soma progressiva no período ou **Tabela por data e item** para alternar entre lançamentos com o subtotal de cada dia e totais por descrição dentro de cada categoria. Para consultar um dia específico, envie `relatório 10/12/2026`.

Para registrar vários gastos de uma vez, envie um por linha ou separe com ponto antes do próximo valor: `23,90, compras, perfume. 15,50, alimentação, almoço`. O bot apresenta todos os itens e o total para confirmação. Se um item não puder ser lido, corrija a mensagem e reenvie o lote inteiro.

Para escolher a data, envie `20/12/2026 | 42,90 | Mercado | Compra` ou `42,90, Mercado, Compra, 2026-12-20`. Cada item de um lote pode ter uma data diferente. Datas posteriores ao dia atual aparecem com **📅 Futuro** e ficam separadas no botão **Gastos futuros**. Ao chegar a data informada, a despesa entra no relatório normal automaticamente; o bot não verifica se o pagamento ocorreu.

Você também pode escrever `registro`, `relatório` ou `gráfico` em uma frase para abrir as opções. Quando uma mensagem não for reconhecida, o bot mostra **Registrar gasto** e **Gerar relatório**.

Os campos também aceitam separadores de pontuação, como `42,90, Mercado, Compra da semana` ou `42,90; Mercado; Compra da semana`. O valor aceita vírgula ou ponto decimal, sem separador de milhar. Use `|` se a categoria tiver pontuação; a descrição pode conter pontuação normalmente. A data é a da mensagem, no fuso `America/Sao_Paulo`. Categorias com nomes diferentes aparecem separadas no gráfico.

## Executar como serviço

Depois de compilar em modo release, instale o serviço:

```sh
sudo adduser --system --group --no-create-home gastos
sudo install -D -m 0755 target/release/gastos-bot /opt/gastos/gastos-bot
sudo install -m 0644 deploy/gastos-bot.service /etc/systemd/system/gastos-bot.service
sudo touch /etc/gastos-bot.env
sudo chmod 0600 /etc/gastos-bot.env
sudoedit /etc/gastos-bot.env
```

No arquivo `/etc/gastos-bot.env`, configure também `GASTOS_DATABASE_URL` com a URL do login do bot no Supabase. A unidade do Debian exige PostgreSQL para evitar iniciar em SQLite por falta de configuração. Mantenha `TELOXIDE_TOKEN` e `GASTOS_USER_ID` nesse mesmo arquivo.

```ini
TELOXIDE_TOKEN=token_do_bot
GASTOS_USER_ID=123456789
```

```sh
sudo systemctl daemon-reload
sudo systemctl enable --now gastos-bot
sudo journalctl -u gastos-bot -f
```

O bot usa SQLite por padrão. Para usar PostgreSQL no Supabase e preservar o histórico, siga o [guia da migração para o Somma](docs/migracao-supabase.md). OCR, transcrição, exclusão de mídia após processamento e sincronização com o Firefly III são integrações futuras. Fotos e áudios não são baixados pelo bot nesta versão.
