# Tabloza Cast

Tabloza Cast è una libreria multipiattaforma in sviluppo per trovare ricevitori sulla LAN e controllare il casting da un’applicazione. Tabloza Companion è il primo host di riferimento. Il core Rust è utilizzabile indipendentemente da Companion.

## Provare la discovery

Con Rust e una connessione alla LAN del ricevitore, esegui dalla radice del progetto:

```sh
cargo run --locked -p cast-cli -- discover --json
```

La CLI ascolta per quattro secondi gli annunci mDNS Google Cast e restituisce uno snapshot JSON degli endpoint IPv4. Un array vuoto indica che durante la finestra non sono stati rilevati ricevitori. Le capacità di riproduzione, pagina web, mirroring e audio restano sconosciute fino alla verifica del dispositivo.

Vedi lo [stato delle verifiche](docs/STATUS.md) e la [roadmap](docs/ROADMAP.md).
