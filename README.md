# Tabloza UnyCast

Tabloza UnyCast è una libreria multipiattaforma in sviluppo per trovare ricevitori sulla LAN e controllare il casting da un’applicazione. Tabloza Companion è il primo host di riferimento. Il core Rust è utilizzabile indipendentemente da Companion.

## Provare la discovery

Con Rust e una connessione alla LAN del ricevitore, esegui dalla radice del progetto:

```sh
cargo run --locked -p cast-cli -- discover --json
```

La CLI ascolta per quattro secondi gli annunci mDNS Google Cast e restituisce uno snapshot JSON degli endpoint IPv4. Un array vuoto indica che durante la finestra non sono stati rilevati ricevitori. Le capacità di riproduzione, pagina web, mirroring e audio restano sconosciute fino alla verifica del dispositivo.

Per cercare ricevitori DLNA MediaRenderer via SSDP su IPv4:

```sh
cargo run --locked -p cast-cli -- discover --json --protocol dlna
```

La ricerca SSDP usa l’interfaccia IPv4 predefinita e mostra solo i ricevitori che annunciano un indirizzo HTTP numerico corrispondente al mittente. Lo snapshot contiene l’endpoint annunciato. La riproduzione DLNA richiede ancora l’integrazione AVTransport.

Per interrogare AVTransport, seleziona un ricevitore e passa il suo campo `description_url`:

```sh
cargo run --locked -p cast-cli -- dlna probe http://192.168.1.20:8080/description.xml --json
```

La sonda restituisce stato, esito e velocità dichiarati dal ricevitore. Accetta URL HTTP con IP locale e interroga il servizio AVTransport sullo stesso host e sulla stessa porta del descrittore.

## Compilare la CLI

```sh
cargo build --workspace --release --locked
```

L’eseguibile è `target/release/unycast` su Linux e macOS e `target\release\unycast.exe` su Windows.

Vedi lo [stato delle verifiche](docs/STATUS.md) e la [roadmap](docs/ROADMAP.md).

## Prototipo pagina evento

Il [prototipo Web Cast](docs/spikes/002-evento-web-cast.md) usa un controller Chrome e il Custom Web Receiver Google Cast per aprire la pagina evento demo. La procedura include configurazione, test automatici e verifica manuale su TV.
