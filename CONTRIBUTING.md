# Contribuire

Esegui i controlli locali prima di proporre modifiche:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Per ogni modifica a un protocollo, documenta separatamente le fixture e le prove su hardware. Per i risultati hardware indica modello, firmware, OS, architettura e scenario riproducibile. Rimuovi credenziali, indirizzi e URL sensibili dai log condivisi.

La licenza MIT per il codice originale è prevista dal piano. L’avviso con il titolare del copyright va confermato dal maintainer.
