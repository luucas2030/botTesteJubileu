#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
saida=${1:-data/somma-sandbox-50-negocios.dump}
mkdir -p "$(dirname "$saida")"
if [ -e "$saida" ]; then
    echo "O arquivo $saida já existe. Informe outro caminho." >&2
    exit 1
fi

temporario=$(mktemp "${saida}.XXXXXX")
container=
limpar() {
    if [ -n "$container" ]; then
        docker stop "$container" >/dev/null 2>&1 || :
    fi
    if [ -f "$temporario" ]; then
        rm -f "$temporario"
    fi
}
trap limpar EXIT

# Sem portas publicadas. O PostgreSQL sai com o contêiner descartável.
container=$(docker run --rm -d --network none --env POSTGRES_HOST_AUTH_METHOD=trust \
    postgres:17-alpine -c log_min_messages=warning)
for tentativa in $(seq 1 30); do
    if docker exec "$container" pg_isready -h 127.0.0.1 -U postgres >/dev/null; then
        break
    fi
    if [ "$tentativa" -eq 30 ]; then
        docker logs "$container"
        exit 1
    fi
    sleep 1
done

psql_teste() {
    docker exec -i "$container" psql -U postgres -v ON_ERROR_STOP=1 "$@"
}

psql_teste -c 'CREATE ROLE anon; CREATE ROLE authenticated; CREATE ROLE service_role;'
psql_teste -1 < supabase/migrations/20261222002724_somma_private_postgres.sql
psql_teste < supabase/seeds/churrascaria-e-negocios.sql
psql_teste < sandbox/qa.sql
psql_teste -c 'ANALYZE;'
docker exec "$container" pg_dump -U postgres -Fc --no-owner --no-acl \
    -n somma -n somma_sandbox > "$temporario"

psql_teste -c 'CREATE DATABASE somma_restore;'
docker exec -i "$container" pg_restore -U postgres --exit-on-error --no-owner --no-acl \
    -d somma_restore < "$temporario"
psql_teste -d somma_restore < sandbox/qa.sql

docker cp sandbox/carga.pgbench "$container:/tmp/carga.pgbench"
docker exec "$container" pgbench -U postgres -n -c "${QA_CLIENTES:-12}" -j "${QA_THREADS:-4}" \
    -T "${QA_SEGUNDOS:-12}" -P 4 -f /tmp/carga.pgbench postgres
psql_teste <<'SQL'
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM somma.messages WHERE conversation_key = 'teste-de-carga')
       OR EXISTS (
           SELECT 1 FROM somma.messages m
           LEFT JOIN somma.operations o ON (m.business_id, m.id) = (o.business_id, o.source_message_id)
           WHERE m.conversation_key = 'teste-de-carga'
           GROUP BY m.id HAVING count(o.id) <> 1
       ) THEN
        RAISE EXCEPTION 'Inconsistência nos eventos concorrentes';
    END IF;
END $$;
SELECT count(*) AS eventos_distintos_sem_duplicatas
FROM somma.messages WHERE conversation_key = 'teste-de-carga';
SQL
psql_teste < sandbox/qa.sql

mv -n "$temporario" "$saida"
if [ -f "$temporario" ]; then
    echo "O destino apareceu durante o QA: $saida" >&2
    exit 1
fi
echo "Banco de exemplo: $saida"
