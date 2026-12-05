#import "style.typ": *

#show: preamble.with(
  title: "Il lavoro remoto",
  subtitle: [File, shell e server dei linguaggi su un'altra macchina, attraverso SSH --- progetto],
)

#set text(lang: "it")

// Le figure disegnano il codice in linea piccolo, come nel manuale.
#let canvas = canvas.with(code-size: 7.4pt)
// Nelle celle strette il testo giustificato apre spazi enormi tra le parole.
#show table: set par(justify: false)
// Ogni figura è un disegno, anche quando nomina del codice.
#set figure(kind: image)
// Un blocco di codice non si spezza tra due pagine.
#show raw.where(block: true): it => block(breakable: false, it)

// Un rimando al manuale per sviluppatori, per etichetta.
#let manuale(etichetta) = text(size: 0.9em, fill: dim)[(manuale, #raw("<" + etichetta + ">"))]

#outline(depth: 2, indent: auto)

// ===========================================================================
= In breve <in-breve>
// ===========================================================================

Questo è il progetto di una funzione che non c'è ancora: lavorare su un'altra
macchina attraverso SSH. Aprire e salvare i suoi file, elencarne le directory
con dired, farvi girare una shell in un buffer con eshell, compilare e cercare
nei suoi progetti, e parlare con un server di un linguaggio che gira là,
accanto ai file. Come vuole `documentazione.typ` per ciò che non è ancora
scritto, il documento dice i mattoni che usa e ciò che manca al nucleo; quando
il codice ci sarà, ciò che resta valido passerà nel manuale e il progetto si
toglierà.

L'editor si può tagliare in due in due punti. Quasi tutto il documento taglia
al disco: il testo resta qui, e un agente sull'altra macchina fa ciò che
tocca i suoi file e i suoi processi. Nel taglio allo schermo (@schermo) un
rsedit gira là con tutto dentro, e quello locale manda i tasti e disegna; i due
tagli condividono ssh e il protocollo, e si completano.

Due vincoli lo guidano: le prestazioni, e il minor numero di crate esterni. Al
secondo la risposta è zero: nessun crate nuovo. Le misure citate sono state
prese su un `sshd` locale (OpenSSH 9.6, Linux) con piccoli programmi di prova,
e le compilazioni per gli altri sistemi in un container Linux x86_64; dove una
cosa non si è potuta provare, il testo lo dice.

#key[
  *Le regole, in sei righe.*
  + *Un nome dice dove.* `/ssh:HOST:/percorso` è un file di un'altra macchina,
    e la directory di un buffer remoto fa partire là anche i processi.
  + *Una connessione per macchina, tenuta.* La apre OpenSSH; file, shell e
    server dei linguaggi passano tutti di lì, senza un'altra autenticazione.
  + *Dall'altra parte, lo stesso codice.* Un agente, `rsedit-agent`, esegue le
    operazioni con le stesse funzioni che l'editor usa sul disco locale.
  + *Una domanda, un giro.* Ciò che chiederebbe molti giri --- una risalita,
    una visita, una ricerca --- si fa dall'altra parte, e torna una risposta.
  + *Il thread dei comandi non aspetta la rete.* Ciò che può durare usa le
    varianti asincrone che ci sono già; ciò che è sincrono ha una scadenza e
    una memoria breve.
  + *Nessun crate nuovo.* La crittografia e l'autenticazione sono di OpenSSH;
    il protocollo è scritto a mano.
]

Chi usa l'editor vedrà questo:

```text
C-x C-f /ssh:dev:/home/leo/proj/src/main.rs    il file, su dev
C-x d   /ssh:leo@10.0.0.7#2222:/etc/            dired su un altro host
M-x eshell        (in un buffer di dev)          una shell su dev
M-x compile, C-x p ...                           compilano e cercano su dev
M-x lsp-mode      (in un file di dev)            rust-analyzer gira su dev
M-x remote-list                                  le connessioni, il loro stato
rsedit --attach dev:lavoro                       la sessione «lavoro» su dev,
                                                 ripresa dov'era (@schermo)
```

`dev` è un nome di `~/.ssh/config`: chiavi, utente, porta, `ProxyJump` e
cifrari sono quelli che l'utente ha già scritto per ssh.

== Dove starà che cosa <dove>

#ref-table(
  columns: (4.1cm, 1fr),
  header: ([Percorso], [Contenuto]),
  [`wire/` (nuovo)], [Il protocollo: le cornici, la codifica dei campi, i tipi dei messaggi (@protocollo). Non sa nulla dell'editor; lo usano l'editor e l'agente.],
  [`host/` (nuovo)], [`Host`, la macchina su cui sta un file o gira un processo, e le sue operazioni (@smistamento): `local.rs` le fa qui con le funzioni senza editor che oggi sono sparse; `remote/` le chiede all'agente: connessione, canali, memoria, avvio, domande di ssh.],
  [`agent/` (nuovo)], [Il ciclo dell'agente: legge le richieste ed esegue `host::local` (@agente). `serve_agent` è nella superficie pubblica.],
  [`managers/connections.rs`, `editor/connections.rs` (nuovi)], [Il compartimento delle connessioni, per chiave, e la sua metà della facciata, come per gli altri compartimenti.],
  [`primitives/`], [Le circa trenta primitive che toccano il disco o avviano processi chiedono a `Host`; le primitive nuove: `file-remote-p`, `file-local-name`, `host-system-type`, `host-getenv`, `host-getenv-names`, `host-executables`, `remote-connect`, `remote-connections`, `remote-disconnect`, `remote-forget-cache`.],
  [`../../agent/` (nuovo crate del workspace)], [`rsedit-agent`: un `main` di poche righe che chiama `rsedit_core::serve_agent`.],
  [`../../build.rs` (nuovo)], [Con la feature `embedded-agents`, la tabella degli agenti che l'eseguibile porta (@distribuzione).],
  [`../../scripts/build-agents.sh` (nuovo)], [Gli agenti per ogni sistema in `target/agents`: `rust-lld` per Linux, cargo-zigbuild per macOS e Windows.],
  [`../../.github/workflows/release.yml`], [Il job `agents`, che il job `build` aspetta.],
  [`../lisp/features/remote.lisp` (nuovo)], [Il comando `remote-list` e la lettura degli host di `~/.ssh/config` per il completamento.],
  [`eshell.lisp`, `lsp.lisp`, `manpage.lisp`], [Pochi cambiamenti, elencati in @eshell, @lsp e @processi.],
  [`screen/` (nuovo)], [Il taglio allo schermo: la fotografia e gli eventi sul filo, con le differenze per riga (@schermo).],
  [`../../src/server/` (nuovo), `../../src/main.rs`], [Il server di una sessione (`--server`), il ponte (`--attach-stdio`) e il client (`--attach`), che disegna con `tui/` e `gui/`.],
)

// ===========================================================================
= I mattoni che ci sono <mattoni>
// ===========================================================================

Il nucleo ha già quasi tutto ciò che il remoto chiede, perché molte sue parti
sono state pensate per un disco lento o per un processo che dialoga. Il
progetto li usa così come sono.

#ref-table(
  columns: (5.4cm, 1fr),
  header: ([Mattone], [Che cosa dà al remoto]),
  [La directory di ogni buffer e `with-directory` #manuale("directory-di-lavoro")], [Un punto solo, `default_directory`, decide dove si legge un nome relativo. Lo stesso punto deciderà su quale macchina parte un processo: dired, compile, eshell e lsp non devono saperlo.],
  [Le varianti asincrone dei file, le corsie e `file-io-timeout` #manuale("file-su-disco")], [Nate per i dischi di rete: una lettura o una scrittura su un thread dedicato, l'esito applicato da `tick`, nessuna coda illimitata. Una lettura remota è un lavoro della stessa forma.],
  [`write_checked` e `FileStamp` #manuale("file-su-disco")], [Il timbro si ricontrolla prima del temporaneo e subito prima del rename. L'agente esegue la stessa funzione sul disco remoto, e tra controllo e rename non c'è la rete.],
  [Le copie di recupero locali #manuale("file-su-disco")], [Già oggi «precedono la scrittura remota» e non ripiegano sulla rete: restano locali, e servono anche a connessione caduta.],
  [La risalita con attesa e memoria #manuale("risalita"); l'indice che non aspetta #manuale("indice-file")], [Le risposte arrivano tardi senza fermare chi chiede; i thread fermi sono limitati (`CLIMBS`, `WALKS`). Un host lento è un disco lento.],
  [I processi dialoganti #manuale("processi-dialoganti")], [I tre tagli (pezzi, righe, messaggi `Content-Length`), la coda limitata che fa aspettare il programma e non l'editor, la sessione propria. Il lettore accetta qualunque `Read`.],
  [Il prompt delle password e `process-send-password` #manuale("password")], [Il segreto non diventa una stringa Lisp. Il ponte delle domande di ssh lo porta a ssh allo stesso modo in cui oggi lo porta a una shell.],
  [I thread dedicati, `Stop::on_cancel`, `shutdown` #manuale("thread-dedicati")], [I thread di una connessione sono thread del WorkManager: elencati da `work-list`, fermati da `stop-worker` e all'uscita.],
  [Le callback dovute #manuale("callback-dovute")], [Una domanda di ssh arriva su un thread qualunque e si apre sul thread dei comandi, tra un comando e l'altro.],
)

Ciò che manca al nucleo:

- un nome che dica una macchina, e le funzioni dei nomi che lo rispettino
  (@nomi);
- un punto di smistamento tra la macchina locale e quelle remote, e una regola,
  controllata da un test, che nessuno lo scavalchi (@smistamento);
- la connessione, il protocollo e l'agente (@connessione, @protocollo,
  @agente);
- il ponte delle domande di ssh: password, chiavi degli host (@askpass);
- poche primitive che dicano com'è la macchina della directory corrente
  (@eshell).

// ===========================================================================
= I nomi <nomi>
// ===========================================================================

Un file remoto si nomina come in TRAMP, che chi viene da Emacs conosce:

```text
/ssh:[UTENTE@]HOST[#PORTA]:PERCORSO
```

#ref-table(
  columns: (6.4cm, 1fr),
  header: ([Nome], [Che cosa nomina]),
  [`/ssh:dev:/home/leo/x.rs`], [`x.rs` sull'host che `~/.ssh/config` chiama `dev`],
  [`/ssh:leo@10.0.0.7#2222:/etc/hosts`], [un host senza voce nella configurazione, con utente e porta],
  [`/ssh:dev:`], [la home dell'utente su `dev`, come directory],
  [`/ssh:dev:~/proj`], [`/ssh:dev:/home/leo/proj`, quando l'agente ha detto la sua home],
)

Il prefisso, fino al secondo `:`, dice la macchina (un indirizzo IPv6 va tra
parentesi quadre, come in TRAMP: `/ssh:[::1]:/tmp`); il resto è un percorso
assoluto di quella macchina, con le sue regole e non con quelle del sistema
locale. Per Linux e macOS sono le regole POSIX: anche in un editor che gira su
Windows, una barra rovesciata in un nome di una macchina Linux è un carattere e
non un separatore. Le macchine Windows hanno un ramo loro (@windows). Il nome resta una stringa, come ogni nome di file
dell'editor: `Buffer::file_path` e `Buffer::directory` non cambiano tipo.

*Le funzioni dei nomi.* In `paths.rs` una funzione, `split_remote`, divide un
nome nel prefisso e nel percorso. Ogni funzione che smonta o compone un nome
senza toccare il disco --- `expand_path_in`, `normalise`, `relative_path`,
`as_directory`, `directory_part`, `last_component`, e `folder_of` di
`editor/directory.rs` --- guarda prima se il nome è remoto: se sì, lavora sul
percorso con le regole POSIX (`normalise_posix`, senza `std::path`) e rimette
il prefisso. Un `..` sopra `/` resta alla radice remota: un nome remoto non
risale mai nel disco locale. Un nome relativo, letto in una directory remota,
è remoto.

#ref-table(
  columns: (4.6cm, 2.4cm, 1fr),
  header: ([Directory], [Nome scritto], [`expand-file-name`]),
  [`/ssh:dev:/home/leo/`], [`src/a.rs`], [`/ssh:dev:/home/leo/src/a.rs`],
  [`/ssh:dev:/home/leo/`], [`../../..`], [`/ssh:dev:/`],
  [`/ssh:dev:/home/leo/`], [`/etc/hosts`], [`/etc/hosts`, locale: un nome assoluto scritto è assoluto],
  [`/home/leo/`], [`/ssh:dev:x`], [`/ssh:dev:/home/leo/x`, dalla home remota],
)

*Due letture di un nome assoluto.* Un nome che l'utente scrive in un prompt
segue la regola di sempre: assoluto vuol dire assoluto, e `/etc/hosts` è il
file locale, come in Emacs. Un nome che viene dalla macchina remota invece ---
l'output di un compilatore, una riga di `grep`, la OSC 7 di una shell, un URI
di un server LSP --- è un nome di quella macchina, e prende il suo prefisso.
In Rust lo fa una funzione sola, `on_host_of(nome, directory)`: un nome
assoluto letto in una directory remota diventa di quell'host. La usa la visita
delle liste di risultati, che già legge i percorsi nella directory della lista
#manuale("risultati"), e con lei compile, grep e occur. In Lisp la stessa
regola è il prefisso della directory davanti al nome, `file-remote-p`: la
usano il filtro di eshell e la traduzione degli URI di lsp.

*La home.* `~`, in un nome remoto, è la home che l'agente dice nel saluto
(@connessione). Finché la connessione non c'è, un nome remoto con `~` resta
com'è; `find-file-async` lo espande quando la connessione risponde, prima di
dare un nome al buffer, così i nomi dei buffer e il controllo «già visitato»
vedono sempre la forma assoluta.

*La chiave della connessione.* Il compartimento delle connessioni le tiene
per prefisso, com'è scritto. Due prefissi possono però parlare della stessa
macchina: un alias di `~/.ssh/config` e il suo indirizzo, o due alias.
`ssh -G HOST` stampa la configurazione che ssh userebbe, utente, nome vero e
porta compresi, in 6 ms (misurato); ma con `CanonicalizeHostname` legge il
DNS, e con `Match exec` esegue comandi, e per questo lo chiede il thread della
connessione, per primo, e non il thread dei comandi. La terna serve al
controllo «già visitato», che confronta terna e percorso: lo stesso file sotto
due alias è un buffer solo. Due alias aprono due connessioni: costano un
processo ssh, e unirle non vale la complicazione.

*Le funzioni per il Lisp*, con i nomi e il significato di Emacs:
`(file-remote-p NOME &optional PARTE)` risponde nil per un nome locale, e il
prefisso per uno remoto, o una sua parte con `'method`, `'user`, `'host`,
`'localname`; `(file-local-name NOME)` toglie il prefisso. I messaggi di
routine accorciano un nome remoto con la home remota, mai con quella locale.
Il completamento dei nomi, dopo `/ssh:`, offre gli host delle righe `Host`
senza caratteri jolly di `~/.ssh/config` e di `known_hosts`: la lettura che
eshell fa già per `ssh <tab>` passa in `remote.lisp`, e la usano tutti e due.

// ===========================================================================
= Lo smistamento <smistamento>
// ===========================================================================

Ogni operazione su un file o su un processo comincia chiedendo su quale
macchina va fatta. `EditorState::host_of(nome)` risponde con un `Host` e il
percorso su quella macchina:

```rust
pub(crate) enum Host {
    Local,
    Remote(Arc<Connection>),
}
```

Per un nome remoto trova la connessione nel compartimento, o la crea, ma non
la aspetta mai (@connessione). Le operazioni sono metodi di `Host`: `Local`
chiama le funzioni che ci sono già, `Remote` manda una richiesta all'agente,
che chiama le stesse funzioni dall'altra parte.

#figure(
  canvas(height: 7.0cm)[
    #group(0.1cm, 0.35cm, 9.2cm, 6.4cm, [macchina locale --- rsedit])
    #group(10.2cm, 0.35cm, 5.9cm, 6.4cm, [macchina remota])

    #node(2.1cm, 1.3cm, 3.4cm, 0.95cm, [thread dei comandi \ primitive, moduli Lisp], fill: accent.lighten(85%))
    #node(2.1cm, 2.75cm, 3.4cm, 0.95cm, [thread dedicati \ file, risalite, processi], fill: accent.lighten(85%))
    #node(6.65cm, 2.0cm, 3.7cm, 1.2cm, [`host_of(nome)` \ dal prefisso del nome \ o dalla directory], fill: paper)
    #node(2.1cm, 4.55cm, 3.4cm, 0.95cm, [`host::local` \ disco e processi di qui])
    #node(6.65cm, 4.0cm, 3.7cm, 1.2cm, [`Connection` \ richieste in volo, canali, \ finestre, memoria], fill: paper)
    #node(6.65cm, 5.95cm, 3.7cm, 0.8cm, [processo `ssh` (OpenSSH)])

    #carrow((3.8cm, 1.4cm), (4.8cm, 1.75cm))
    #carrow((3.8cm, 2.65cm), (4.8cm, 2.25cm))
    #carrow((4.8cm, 2.45cm), (3.0cm, 4.07cm), label: [locale], dx: 0.5cm, dy: 0.15cm)
    #carrow((6.65cm, 2.6cm), (6.65cm, 3.4cm), label: [remoto], dx: 0.55cm)
    #carrow((6.65cm, 4.6cm), (6.65cm, 5.55cm), label: [due thread, due pipe], dx: 1.25cm)

    #node(13.15cm, 5.95cm, 5.3cm, 0.8cm, [`sshd` → `sh -c` → `exec rsedit-agent`])
    #node(13.15cm, 4.0cm, 5.3cm, 1.2cm, [`rsedit-agent` \ lettore, scrittore, pool del disco, \ processi, sorveglianza dei file], fill: paper)
    #node(13.15cm, 2.0cm, 5.3cm, 1.2cm, [disco remoto \ shell, compilatori, server LSP])

    #carrow((8.5cm, 5.95cm), (10.5cm, 5.95cm), label: [TCP, cifrato], dy: -0.27cm)
    #carrow((13.15cm, 5.55cm), (13.15cm, 4.6cm))
    #carrow((13.15cm, 3.4cm), (13.15cm, 2.6cm), label: [lo stesso codice], dx: 1.2cm)
  ],
  caption: [
    Lo smistamento. Ciò che una primitiva chiede va a `host::local`, o a una
    connessione, che lo porta all'agente; l'agente lo esegue con
    `host::local`. In azzurro i thread.
  ],
)

#ref-table(
  columns: (3.0cm, 4.8cm, 1.9cm, 1fr),
  header: ([Operazione], [Qui: la funzione che c'è], [Là], [Chi la usa]),
  [`stat`], [`FileStamp::try_of`, `metadata`], [`Stat`], [`file-exists-p`, `file-directory-p`, `cd`, il watcher],
  [`read`], [la lettura dei byte di `read_text`; la decodifica resta qui], [`Read`], [`find-file`, `revert-buffer`, `read-file-to-string`],
  [`write_checked`], [`disk::write_checked`], [`Write`], [`save-buffer`, `write-file` e le loro varianti],
  [`list_dir`], [`directory_entries`], [`List`], [`list-dir`, dired, il completamento dei nomi],
  [`delete`, `rename`, `copy`, `make_dir`], [i corpi delle primitive di `filesystem.rs`], [uno per ciascuna], [dired],
  [`locate`], [`dominating_directory` con `symlink_metadata`], [`Locate`], [`locate-dominating-file`, `project-root`],
  [`walk_files`], [`walk_files`], [`Walk`], [`directory-files-recursive`],
  [`index`], [la visita di `file_index.rs`, con le `Rules` di `ignore.rs`], [`Index`], [`file-index`, `project-find-file`],
  [`grep`], [`walk_files`, `file_text`, `Pattern::scan`], [`Grep`], [`grep--scan`],
  [`spawn`], [lo `start` di `processes.rs` e di `shell.rs`, con `child_process.rs`], [`Spawn`], [`process-start`, `shell-command-start`, `shell-command-to-string`],
  [`environment`, `executables`], [`std::env`, le directory del `PATH`], [`Env`, `Executables`], [`host-getenv`, `host-executables`],
)

*Le funzioni senza editor, in un posto solo.* Oggi le operazioni pure sono
sparse: `walk_files` in `primitives/filesystem.rs`, `file_text` in
`primitives/occur.rs`, `dominating_directory` in `editor/locate.rs`, la visita
dell'indice in `editor/file_index.rs`, i pattern in `editor/ignore.rs`, il
gruppo e la sessione in `primitives/child_process.rs`. La prima fase le
raccoglie in `host/local.rs` e nei suoi vicini, senza cambiarle; i loro
chiamanti di oggi le chiamano da lì. `host/` sta nella mappa di `lib.rs` dopo
`text/`: usa `buffer/` (il disco, le codifiche), `text/` (la ricerca), `wire/`
e `work/`, e non nomina `EditorState`. Ciò che gli serve dell'editor ---
l'ambiente dei processi locali, l'avvio di un thread dedicato con
`spawn_work`, il modo di lasciare una callback --- glielo passa chi lo chiama.

*La regola.* Fuori da `host/local.rs` nessuno tocca il disco né avvia un
processo: niente `std::fs`, niente `Path::is_dir` o `exists`, niente
`Command::new`. Fanno eccezione i file dell'editor stesso, che sono sempre
locali: configurazione, dati distribuiti, cache, copie di recupero, sessione,
log (`paths.rs`, `shipped_data.rs`, `editor/loader.rs`, `editor/session.rs`,
`editor/boot.rs`, `editor/log.rs`, `managers/log.rs`, `jobs/autosave.rs` e la
copia di recupero di `editor/file_io.rs`). Oggi gli accessi al disco dei file
dell'utente e gli avvii di processi sono in una quindicina di file, metà in
`primitives/`; un test, come `layering_tests`, tiene l'elenco dei file
ammessi, e un accesso nuovo altrove lo fa fallire finché non passa da `Host`.

*Le corsie per host.* I limiti di `Lane` (due letture, quattro scritture, due
controlli) oggi si contano per tutto l'editor. Si conteranno per host: un host
che non risponde tiene occupate le sue corsie, non quelle dei file locali.

// ===========================================================================
= La connessione <connessione>
// ===========================================================================

== Aprirla <aprire>

Una connessione è un processo `ssh` di OpenSSH, avviato senza shell in una
sessione propria (`in_own_session`), con le pipe di stdin, stdout e stderr:

```text
ssh -T -e none -o ControlMaster=no -o ClearAllForwardings=yes
    -o ServerAliveInterval=15 -o ServerAliveCountMax=3
    [-l UTENTE] [-p PORTA] [remote-ssh-options ...] HOST "sh -c '...'"
```

#ref-table(
  columns: (4.6cm, 1fr),
  header: ([Opzione], [Perché]),
  [`-T`], [Niente pseudoterminale: il canale è un tubo di byte. Provato: un MiB casuale e i 256 valori di un byte tornano identici.],
  [`-e none`], [Nessun carattere di escape: un `~.` nei dati non chiude la connessione.],
  [`ControlMaster=no`], [Usa il master che l'utente ha già aperto, se c'è (11 ms invece di 200 per aprire una sessione, misurato), e non ne diventa uno: chiudere l'editor non chiude le sessioni dell'utente. Senza master si connette da sé, e non lascia un socket (provato).],
  [`ClearAllForwardings=yes`], [Gli inoltri di porta di `~/.ssh/config` sono della sessione di chi lavora; qui fallirebbero, con le porte già prese.],
  [`ServerAlive...`], [Una connessione muta si chiude dopo 45 s, invece che dopo le due ore di TCP.],
  [nient'altro], [Chiavi, agente, `ProxyJump`, compressione e cifrari li decide `~/.ssh/config`. `remote-ssh-program` e `remote-ssh-options` cambiano il programma e aggiungono opzioni.],
)

Senza un terminale ssh fa le sue domande attraverso un programma, e il
processo ha `SSH_ASKPASS`, `SSH_ASKPASS_REQUIRE=force` e il socket del ponte
nell'ambiente (@askpass).

Il comando è uno script POSIX, lo stesso per ogni host Linux e macOS (Windows ha
un avvio suo, @windows), che cerca l'agente e lo esegue, o chiede di
riceverlo:

```sh
d=${XDG_CACHE_HOME:-$HOME/.cache}/rsedit/agent/0.3.0
a=$d/rsedit-agent
[ -x "$a" ] && exec "$a"
printf 'RSEDIT-NEED %s %s\n' "$(uname -s)" "$(uname -m)"
mkdir -p "$d" && t=$a.$$ && IFS= read -r n &&
  dd bs=1 count="$n" of="$t" 2>/dev/null &&
  chmod 700 "$t" && mv "$t" "$a" && exec "$a"
echo RSEDIT-FAILED; exit 1
```

#figure(
  canvas(height: 7.6cm)[
    #lane(1.6cm, 0cm, 7.5cm, [editor], fill: accent.lighten(85%), w: 2.4cm)
    #lane(5.4cm, 0cm, 7.5cm, [`ssh`])
    #lane(9.6cm, 0cm, 7.5cm, [`sh -c` (lo script)])
    #lane(14.0cm, 0cm, 7.5cm, [`rsedit-agent`], fill: accent.lighten(85%))

    #msg(1.6cm, 5.4cm, 1.25cm, [avvio, senza terminale])
    #msg(5.4cm, 9.6cm, 1.85cm, [chiave o password; il comando])
    #self-msg(9.6cm, 2.2cm, [agente? no])
    #msg(9.6cm, 1.6cm, 3.05cm, [`RSEDIT-NEED Linux x86_64`], dash: "dashed")
    #msg(1.6cm, 9.6cm, 3.6cm, [la lunghezza, poi i byte dell'agente])
    #self-msg(9.6cm, 3.95cm, [`dd`, `chmod`, `mv`])
    #msg(9.6cm, 14.0cm, 4.85cm, [`exec`])
    #msg(14.0cm, 1.6cm, 5.45cm, [saluto: versione, sistema, home, shell], dash: "dashed")
    #msg(1.6cm, 14.0cm, 6.05cm, [richieste, una dietro l'altra])
    #msg(14.0cm, 1.6cm, 6.65cm, [risposte, nell'ordine in cui finiscono], dash: "dashed")
    #seq-note(9.9cm, 6.95cm)[le volte dopo: agente? sì, `exec` subito]
  ],
  caption: [
    La prima connessione a un host. Le volte dopo lo script trova l'agente e
    lo esegue: il saluto è la prima cosa che arriva.
  ],
)

- *Una connessione sola, anche la prima volta.* L'editor manda la lunghezza e
  i byte solo dopo `RSEDIT-NEED`, che dice per quale sistema. `read` di una
  shell legge una riga un byte alla volta, e `dd bs=1` esattamente quei byte:
  ciò che segue resta nello stdin e arriva all'agente intatto (provato). Un
  byte per chiamata costa: 1,5 MB si ricevono in 0,7 s invece di 0,2, una
  volta per versione e per host. La forma con due connessioni chiederebbe
  una seconda autenticazione, e una seconda password, dove non c'è un master.
- *La directory dell'agente* porta la versione di `rsedit_core`, l'unica
  cosa che lo script può sapere prima che la macchina dica com'è fatta: un
  editor nuovo trova la sua, uno vecchio la sua, e due che installano insieme
  scrivono due temporanei e un `mv` vince, con gli stessi byte. L'agente,
  all'avvio, toglie le versioni oltre le due più recenti.
- *L'hash nel saluto.* Tra due compilazioni della stessa versione il codice
  cambia. Il saluto dice l'hash dell'eseguibile (FNV-1a a 64 bit, come il
  timbro dei dati di `build.rs`); se non è quello dell'agente che l'editor ha
  per quel sistema, l'editor manda il suo con una richiesta `Install`, e
  l'agente lo scrive accanto a sé, lo rinomina sul proprio file e si riesegue
  con `exec`, sullo stesso stdin e lo stesso stdout: un saluto nuovo, nella
  stessa connessione. Dopo `Install` l'editor non manda nulla fino al saluto,
  così l'agente vecchio non ha letto niente che il nuovo perderebbe.
- *Ciò che la shell stampa prima.* Un `.bashrc` che scrive qualcosa anche
  senza terminale è un guasto classico di scp e rsync. L'editor scarta il
  testo prima della prima riga che comincia con `RSEDIT-` o della cornice del
  saluto, fino a 64 KiB, e lo mette nel log con un avviso che nomina il file da
  guardare.
- *Il saluto* (@protocollo) dice la versione del protocollo e dell'agente,
  l'hash, il sistema e l'architettura, il nome della macchina, l'utente, la
  home, la shell di login e il `PATH` della sessione.
- *Un agente che manca.* Se l'editor non ne ha uno per il sistema che
  `RSEDIT-NEED` dice, per esempio `Linux armv7l` (@piattaforme), la connessione
  si chiude, e il messaggio nomina il sistema e il comando che costruisce
  l'agente.

== La vita di una connessione <vita>

#figure(
  canvas(height: 4.0cm)[
    #node(1.7cm, 1.1cm, 2.6cm, 0.75cm, [`connecting`], fill: paper)
    #node(1.7cm, 3.1cm, 2.6cm, 0.75cm, [`installing`], fill: paper)
    #node(6.9cm, 1.1cm, 2.6cm, 0.75cm, [`ready`], fill: accent.lighten(85%))
    #node(12.6cm, 1.1cm, 3.0cm, 0.75cm, [`unresponsive`], fill: paper)
    #node(9.7cm, 3.1cm, 4.4cm, 0.75cm, [`lost` o `closed`: finita], fill: paper)

    #carrow((3.0cm, 1.1cm), (5.6cm, 1.1cm), label: [saluto], dy: -0.25cm)
    #carrow((1.7cm, 1.48cm), (1.7cm, 2.72cm), label: [`RSEDIT-NEED`, o un altro hash], dx: 1.55cm)
    #carrow((3.0cm, 2.9cm), (5.9cm, 1.48cm), label: [saluto], dx: 0.95cm, dy: 0.45cm)
    #carrow((8.2cm, 0.98cm), (11.1cm, 0.98cm), label: [10 s senza nulla], dy: -0.25cm)
    #carrow((11.1cm, 1.25cm), (8.2cm, 1.25cm), label: [una cornice], dy: 0.25cm)
    #carrow((6.9cm, 1.48cm), (8.6cm, 2.72cm), label: [`ssh` finisce], dx: -1.0cm, dy: 0.05cm)
    #carrow((12.6cm, 1.48cm), (11.0cm, 2.72cm), label: [45 s: `ssh` chiude], dx: 1.25cm, dy: 0.05cm)
  ],
  caption: [
    Gli stati di una connessione. `closed` è una chiusura chiesta, da
    `remote-disconnect` o dopo `remote-idle-timeout` senza uso; `lost` tutte
    le altre.
  ],
)

- *I thread.* Tre thread dedicati del WorkManager, avviati con `spawn_work`:
  `ssh HOST` legge lo stdout di ssh e smista ciò che arriva; `ssh HOST out`
  scrive le cornici in coda; `ssh HOST errors` legge lo stderr di ssh, a righe,
  nel log, e ne tiene le ultime per il messaggio di un fallimento. Lo `Stop`
  della connessione uccide ssh, che chiude le pipe e sblocca le letture:
  `stop-worker` con il nome, e `shutdown` all'uscita, li fermano come ogni altro
  thread.
- *Il battito.* Un `Ping` ogni 5 s in cui non si è mandato altro; il `Pong`
  misura il ritardo, che `remote-list` mostra. Una connessione da cui non
  arriva niente per 10 s mentre qualcosa aspetta diventa `unresponsive`: le
  domande sincrone falliscono subito invece di aspettare la loro scadenza, e
  la prima cornice la rimette `ready`.
- *La caduta.* Quando ssh finisce, ciò che aspettava una risposta riceve
  `RemoteError::Lost`; una scrittura in volo diventa `WriteFailure::Uncertain`,
  e il buffer resta modificato con la sua copia di recupero, come per ogni
  esito non verificabile; i processi ricevono `exit` con lo stato `lost`; le
  sorveglianze finiscono. I buffer restano, con il loro testo. La connessione
  si riapre alla prima operazione che la chiede, e la cache delle password
  (@askpass) evita di solito una domanda.
- *L'altra parte.* Quando ssh muore, l'agente vede la fine del suo stdin dopo
  2 ms (misurato, con `KILL` a ssh) e chiude tutti i suoi gruppi di processi.
  Una rete che tace senza chiudere, invece, `sshd` non la vede per ore:
  `ClientAliveInterval` è spento per default, e il keepalive di TCP aspetta due
  ore. L'agente ha per questo un suo orologio: niente dal client per 60 s,
  quattro battiti persi, e chiude come se lo stdin fosse finito. Sulla
  macchina remota non restano server orfani.
- *Il thread dei comandi non apre connessioni.* Aprire può costare secondi e
  una password, e la password si chiede proprio sul thread dei comandi:
  aspettarla lì sarebbe uno stallo. Una primitiva sincrona su un host non
  connesso fallisce subito, dicendo che si sta connettendo, e avvia la
  connessione. I tre ingressi da cui di solito comincia il lavoro su un host
  --- `find-file-async` (e quindi `C-x C-f`), `dired` ed `eshell` --- chiedono
  la connessione con `remote-connect` e continuano nella sua callback.

// ===========================================================================
= Il protocollo <protocollo>
// ===========================================================================

Binario, a cornici, scritto a mano in `wire/`, uguale nei due versi. Le
richieste hanno un numero, e più richieste sono in volo insieme: l'editor non
aspetta una risposta per mandare la richiesta dopo, e l'agente risponde
nell'ordine in cui finisce.

#figure(
  canvas(height: 1.7cm)[
    #node(1.3cm, 0.55cm, 2.4cm, 0.7cm, [lunghezza `u32`], fill: paper)
    #node(3.35cm, 0.55cm, 1.7cm, 0.7cm, [tipo `u8`], fill: paper)
    #node(5.4cm, 0.55cm, 2.4cm, 0.7cm, [numero `u32`], fill: paper)
    #node(10.6cm, 0.55cm, 8.0cm, 0.7cm, [contenuto: i campi del tipo, in ordine, senza nomi])
    #note(0.1cm, 1.1cm)[nove byte di testata, little-endian; la lunghezza è quella del contenuto, al più `MAX_FRAME` (1 MiB)]
  ],
  caption: [Una cornice. Il numero è quello della richiesta, o del canale per i dati di un processo.],
)

*I campi.* Interi a larghezza fissa, little-endian; `bytes` è una lunghezza
`u32` seguita dai byte. Un percorso è `bytes`, perché un nome Unix non è per
forza UTF-8. Un timbro è un `i64` di secondi, un `u32` di nanosecondi, con
un segno per l'istante assente, e un `u64` di lunghezza: un `FileStamp`. Un
errore è il genere (`io::ErrorKind`, in un `u8`), il codice del sistema e il
messaggio. Il `Writer` e il `Reader` di `wire/` sono un paio di centinaia di
righe, condivise con l'agente.

#ref-table(
  columns: (2.2cm, 1.9cm, 1fr),
  header: ([Tipo], [Verso], [Contenuto]),
  [`Hello`], [agente →], [versione del protocollo, versione e hash dell'agente, sistema, architettura, host, utente, home, shell, `PATH`],
  [`Request`], [→ agente], [l'operazione, in un `u8`, e i suoi argomenti],
  [`Part`], [entrambi], [un pezzo di una risposta lunga (i byte di un file, un blocco di nomi o di righe trovate), o di una richiesta lunga (i byte di una scrittura)],
  [`Reply`], [agente →], [la risposta, o la fine di una risposta a pezzi],
  [`Fail`], [agente →], [l'errore di una richiesta],
  [`Cancel`], [→ agente], [smettere: una visita o una ricerca esce alla directory seguente],
  [`Data`, `Eof`], [entrambi], [i byte di un canale di un processo (stdin, stdout, stderr), la sua fine],
  [`Window`], [entrambi], [quanti byte in più l'altra parte può mandare su un canale],
  [`Exit`], [agente →], [come è finito un processo],
  [`Event`], [agente →], [un file sorvegliato è cambiato o non c'è più],
  [`Ping`, `Pong`], [entrambi], [il battito, e la misura del ritardo],
)

#ref-table(
  columns: (2.7cm, 5.2cm, 1fr),
  header: ([Operazione], [Argomenti → risposta], [Note]),
  [`Stat`, `StatMany`], [percorsi → genere, lunghezza, istante, permessi, o assente], [`StatMany` è per chi controlla molti file insieme],
  [`Read`], [percorso, limite → timbro, poi i byte a pezzi], [timbro e byte dello stesso file aperto: nessun secondo giro],
  [`Write`], [percorso, timbro atteso, byte a pezzi → timbro nuovo, o conflitto con il timbro trovato, o esito incerto], [`write_checked`, dall'altra parte],
  [`List`], [directory → nomi, generi, lunghezze, istanti], [ciò che dired e il completamento chiedono, in un giro],
  [`Delete`, `Rename`, `Copy`, `MakeDir`], [come le primitive], [sulla stessa macchina; tra due macchine `Copy` passa dall'editor],
  [`Locate`], [partenza, nomi, la più alta? → directory o nil], [la risalita intera in un giro],
  [`Walk`, `Index`], [radice, regole, limite → blocchi di percorsi relativi, poi completo o troncato], [un blocco ogni 512 nomi o 20 ms, come `show`],
  [`Grep`], [radice, pattern, `regexp`, maiuscole, esclusioni, limite → blocchi di righe trovate], [solo ciò che si trova attraversa la rete],
  [`Spawn`], [argomenti, directory, variabili, sessione o gruppo, errori uniti → numero del processo], [poi `Data`, `Window`, `Eof`, `Exit`],
  [`Signal`, `Stop`], [processo, segnale], [`Stop` è `TERM` e `CONT`, e `KILL` dopo `GRACE`, contati dall'agente],
  [`Env`, `Executables`], [→ l'ambiente di login; i nomi dei programmi del `PATH`], [per eshell],
  [`Watch`, `Unwatch`], [numero, percorso, timbro], [poi `Event`],
  [`Install`], [i byte di un agente, a pezzi → un `Hello` nuovo], [l'agente si sostituisce e si riesegue (@aprire)],
)

== Canali e finestre <finestre>

I dati di un processo viaggiano su canali, uno per verso e per pipe. Ogni
canale ha una finestra, 256 KiB all'inizio: chi manda non supera i byte che
l'altro ha concesso, e l'altro concede di nuovo quando chi li usa li ha presi.
Così la contropressione è quella di un processo locale: un modo che non prende
le consegne riempie la coda dell'`Exchange`, il lettore aspetta, la finestra non
si riapre, l'agente smette di leggere la pipe del programma, e il programma
aspetta. L'editor no, e nemmeno gli altri canali della stessa connessione.

== Chi passa prima <precedenza>

Una connessione ssh ha una finestra sua, 2 MiB in OpenSSH, e dietro di lei i
buffer di TCP: ciò che lo scrittore ha già dato a ssh non si scavalca più. Se
la lettura di un file grande riempisse la pipe, una risposta di un server LSP
aspetterebbe dietro megabyte. Per questo i due scrittori, dell'editor e
dell'agente, tengono tre code e decidono loro che cosa dare a ssh.

#figure(
  canvas(height: 3.9cm)[
    #node(2.6cm, 0.8cm, 4.8cm, 0.7cm, [controllo: risposte, `Window`, `Ping`], fill: paper)
    #node(2.6cm, 1.95cm, 4.8cm, 0.7cm, [interattivo: shell, server LSP], fill: paper)
    #node(2.6cm, 3.1cm, 4.8cm, 0.7cm, [grosso: file, visite, ricerche], fill: paper)
    #node(8.4cm, 1.95cm, 3.4cm, 1.4cm, [scrittore: \ prima il controllo, \ poi a turno, 16 KiB], fill: accent.lighten(85%))
    #node(13.6cm, 1.95cm, 4.2cm, 1.0cm, [stdin di `ssh` \ → finestra di SSH, TCP])
    #carrow((5.0cm, 0.85cm), (6.7cm, 1.6cm))
    #carrow((5.0cm, 1.95cm), (6.7cm, 1.95cm))
    #carrow((5.0cm, 3.05cm), (6.7cm, 2.3cm), label: [una finestra in volo], dx: 1.7cm, dy: 0.3cm)
    #carrow((10.1cm, 1.95cm), (11.5cm, 1.95cm))
  ],
  caption: [
    Le code di uno scrittore. Ciò che è grosso si taglia in pezzi di 16 KiB, e
    ne resta in volo al più il prodotto di banda e ritardo misurati.
  ],
)

- *Il controllo prima, poi a turno.* Una cornice di controllo esce appena
  c'è; le altre a turno tra le code e tra i canali, al più 16 KiB per volta.
- *Il grosso ha una finestra sua*, dal prodotto della banda osservata e del
  ritardo minimo dei `Pong`, tra 64 KiB e 4 MiB. È il minimo che tiene piena la
  linea, e una cornice interattiva aspetta dietro al più un giro in più,
  invece che dietro un file intero.
- *Fermare una risposta lunga.* `Cancel` ferma la lettura, la visita o la
  ricerca alla prossima occasione; i pezzi già in viaggio si scartano.

== Le versioni <versioni>

L'editor e l'agente vengono dallo stesso sorgente, e un editor parla solo con
l'agente che porta con sé: il saluto ne dice versione e hash, e un agente
diverso si sostituisce con `Install` prima di ogni altra richiesta. Il
protocollo è quindi interno, e cambiarlo non chiede compatibilità, tranne in
due punti: la cornice del saluto e la richiesta `Install` restano le stesse
per sempre, perché sono ciò con cui un editor nuovo parla a un agente vecchio.

// ===========================================================================
= L'agente <agente>
// ===========================================================================

`rsedit-agent` è un eseguibile piccolo che parla il protocollo sul suo stdin e
sul suo stdout ed esegue le operazioni con `host::local`: la scrittura atomica
è `write_checked`, le regole di esclusione sono quelle di `ignore.rs`, la
ricerca è `Pattern::scan` con lo stesso crate `regex`, un processo parte con
`in_own_session`. Non è una seconda implementazione: è la stessa, sull'altra
macchina, e per costruzione un file remoto si scrive, si visita e si cerca come
uno locale.

- *I thread.* Il principale legge le cornici e smista; uno scrittore tiene le
  tre code; un pool di quattro thread esegue le operazioni sul disco, così una
  `stat` appesa su un disco di rete dell'altra macchina ferma un thread e non
  l'agente; ogni processo ha i suoi lettori, il suo scrittore e chi lo
  aspetta; un thread sorveglia i file.
- *I processi.* In una sessione propria i processi dialoganti, in un gruppo
  proprio i comandi di shell, come in locale. `Stop` conta `GRACE` dall'altra
  parte: il `KILL` arriva anche se la connessione è caduta nel frattempo. Alla
  fine dello stdin, o dopo 60 s senza battito, l'agente manda `TERM` e poi
  `KILL` a tutti i suoi gruppi ed esce.
- *La sorveglianza.* `Watch` dà all'agente un percorso e il suo timbro;
  l'agente lo confronta con il disco a ogni `watch-file-interval`, che
  l'editor gli passa, e manda `Event` solo quando cambia. Mentre niente
  cambia, sulla rete non passa niente. `inotify` su Linux, con tre
  dichiarazioni `extern "C"`, è un miglioramento successivo, non una
  condizione.
- *L'ambiente di login.* `sshd` avvia l'agente con una shell non interattiva,
  e il suo `PATH` spesso non è quello di un terminale: `.profile` e
  `.bash_profile` non si leggono. L'agente chiede una volta l'ambiente di una
  shell di login, `$SHELL -l -i -c 'exec AGENTE --print-env'`, con lo stdin su
  `/dev/null` e 5 s di tempo, e l'agente in quel modo scrive il suo ambiente
  separato da byte nulli: nessuna lettura dell'output di `env`, che si rompe su
  un valore con un a capo. È l'ambiente di ogni processo che avvia, e di
  `host-getenv` e `host-executables`. Se la shell non risponde in tempo, vale
  l'ambiente della sessione, e il log lo dice.
- *Che cosa non fa.* Non apre porte, non diventa un demone, non ha un
  interprete: un `main` di poche righe, e il resto è `rsedit_core` che il
  linker riduce a ciò che l'agente chiama.

*La misura.* Un sostituto che collega ciò che l'agente collega --- la libreria
standard, `regex`, thread, pipe, processi, socket Unix --- compilato con il
profilo dell'editor più `panic = "abort"`, pesa tra 1,2 e 1,7 MB a seconda del
sistema (@incrociata). Il protocollo aggiunge poco. L'editor, che porta egui e
crossterm, è molte volte più grande.

*Da dove viene.* L'eseguibile dell'editor porta con sé gli agenti per i sistemi
remoti che conosce, e li manda dalla memoria; come si costruiscono e si
distribuiscono lo dice @distribuzione. Per Linux l'agente è statico, con musl:
un eseguibile collegato con la glibc di oggi non parte su una distribuzione di
cinque anni fa.

*Dove lo mette sull'altra macchina.* In
`${XDG_CACHE_HOME:-$HOME/.cache}/rsedit/agent/VERSIONE/`, una directory
`0700`, sempre con un temporaneo e un `mv`: dello script la prima volta,
dell'agente stesso con `Install`. Su Windows in
`%LOCALAPPDATA%\rsedit\agent\VERSIONE\` (@windows).

// ===========================================================================
= Le piattaforme <piattaforme>
// ===========================================================================

Quali agenti servono lo decide la macchina remota, non quella su cui gira
l'editor: un editor su Windows che lavora su un server Linux usa l'agente
Linux. Il saluto dice sistema e architettura, e l'agente si sceglie da lì.

#ref-table(
  columns: (3.4cm, 4.0cm, 1fr),
  header: ([Macchina remota], [Agente], [Che cosa serve]),
  [Linux x86_64 e aarch64], [`linux-x86_64`, `linux-aarch64`, statici con musl], [Niente di più: lo script POSIX e l'agente come descritti. Coprono quasi tutti i server, Graviton e Raspberry a 64 bit compresi.],
  [macOS], [`macos-universal`, arm64 e x86_64 in un file], [Lo stesso script e lo stesso codice; un eseguibile firmato (@macos).],
  [Windows con OpenSSH Server], [`windows-x86_64`], [Un altro avvio, un altro genere di nomi, l'agente Windows (@windows).],
  [Altre: FreeBSD, ARM a 32 bit, glibc molto vecchie], [nessuno, per ora], [Il modo senza agente, quando ci sarà (@fasi); intanto un messaggio che nomina il sistema.],
)

*Come fa VS Code.* Remote-SSH fa in sostanza la stessa cosa: usa l'`ssh` del
sistema, riconosce la piattaforma remota, o gliela si dice con
un'impostazione, ed esegue uno script d'installazione in bash per Linux e
macOS, in PowerShell per Windows. Il server che installa è un programma
Node.js di decine di MB, compilato per ogni piattaforma a ogni versione; lo
scarica la macchina remota da un CDN di Microsoft, o, se la macchina non ha
internet, il client, che poi lo copia con scp. Il server ascolta su una porta
di quella macchina, raggiunta con un inoltro di ssh e protetta da un gettone.
Nemmeno VS Code arriva ovunque: Linux x86_64 e ARM con una glibc abbastanza
recente, macOS, Windows. La differenza con questo progetto non è tecnica ma di
distribuzione: qui non c'è un CDN, e gli agenti viaggiano dentro l'eseguibile.

== macOS <macos>

- *Lo script è lo stesso.* `sh`, `uname`, `dd`, `mkdir` e `mv` ci sono, e
  `uname -s` risponde `Darwin`. Sulla macchina va acceso «Login remoto».
- *Il codice è lo stesso.* Sessione propria, gruppi, segnali e
  `write_checked` sono POSIX. La libreria di sistema non è statica come musl,
  ma Apple ne tiene stabile l'interfaccia: basta compilare per una versione
  minima del sistema abbastanza vecchia.
- *La firma.* Su Apple Silicon il sistema non esegue un programma arm64 senza
  firma; ne basta una ad hoc, senza certificato, e il linker di Zig la mette
  (@incrociata). Che ci sia è verificato; che il sistema la accetti si
  verifica solo su un Mac. Un file scritto da `dd` in una sessione ssh non
  dovrebbe avere l'attributo di quarantena, che mettono i programmi che
  scaricano, e Gatekeeper non dovrebbe fermarlo: anche questo si prova su un
  Mac.
- *La shell.* Quella di login è zsh, che eshell non ha tra i suoi profili: si
  usa sh, finché qualcuno non scrive un profilo per zsh.

== Windows <windows>

Una macchina Windows con OpenSSH Server, una funzione facoltativa del sistema
da Windows 10, chiede tre cose in più.

+ *Un altro avvio.* La shell di OpenSSH Server su Windows è cmd, o PowerShell
  se configurata così: lo script POSIX non gira. La prima volta l'editor prova
  lo script; se a rispondere è cmd (`'sh' is not recognized`), si riconnette
  con l'avvio per Windows e lo ricorda per quell'host con `set-session-value`.
  Un'impostazione, `remote-host-systems`, lo può dire prima, e risparmiare il
  primo tentativo. L'avvio per Windows è più semplice dello script: se
  l'agente c'è, il comando di ssh è l'agente stesso, nella sintassi della
  shell che ha risposto, e riceve lo stdin e lo stdout del canale; se non c'è,
  l'editor lo copia prima con SFTP, che OpenSSH su Windows ha, in una
  connessione a parte, una volta per versione. Windows non ha `exec`: un
  agente che si sostituisce con `Install` rinomina il proprio file, cosa che
  su Windows si può fare mentre gira, avvia il nuovo con gli stessi handle e
  aspetta che finisca.
+ *Un altro genere di nomi.* Le funzioni dei nomi suppongono un percorso
  POSIX. Il saluto dice il genere dei nomi dell'host, e per Windows le funzioni
  pure hanno un ramo loro: la lettera dell'unità, `\` e `/` come separatori, i
  nomi confrontati senza badare alle maiuscole nel controllo «già visitato».
  Un nome si scrive `/ssh:winbox:C:/Users/leo/x.txt`. Il ramo non può usare
  `std::path`, che nell'editor segue le regole del sistema locale e non quelle
  della macchina remota.
+ *Un agente Windows.* È il codice che l'editor usa già quando gira su
  Windows: la scrittura di `write_checked`, i processi senza gruppi né `TERM`,
  che `process-stop` uccide e `process-signal` non raggiunge, i profili cmd e
  PowerShell di eshell, che `host-system-type` sceglie. Un comando di shell è
  `cmd /C`, perché lo decide il sistema dell'host e non quello locale.
  L'ambiente di login non serve: su Windows è quello della sessione.

// ===========================================================================
= Costruire e distribuire gli agenti <distribuzione>
// ===========================================================================

L'eseguibile dell'editor porta con sé gli agenti, come porta già i moduli, i
temi e le pagine #manuale("dati-distribuiti"): resta tutto ciò che c'è da
copiare, e funziona anche quando la macchina remota non ha internet. Editor e
agenti vengono dalla stessa compilazione, e il controllo dell'hash nel saluto
torna sempre.

== Due passi <due-passi>

Cargo stabile non sa dire «compila prima il binario `rsedit-agent` del
workspace, per altri sistemi, e poi mettilo dentro `rsedit`»: le dipendenze da
artefatti (`-Z bindeps`) sono ancora instabili. Un cargo lanciato da un
`build.rs` vorrebbe un'altra directory `target`, per non bloccarsi su quella in
uso, ricompilerebbe il nucleo da capo e si porterebbe dentro la compilazione
incrociata. La costruzione ha quindi due passi:

+ gli agenti, per ogni sistema, in `target/agents/SISTEMA-ARCH/`, con un file
  `SHA256SUMS` accanto;
+ l'editor, con la feature `embedded-agents`.

== La feature `embedded-agents` <feature>

- *Spenta per default.* Senza di lei `cargo build` resta quello di oggi, e chi
  sviluppa non ha bisogno di compilatori incrociati: l'editor cerca gli agenti
  fuori da sé.
- *Nel crate `rsedit`, non in `rsedit_core`.* L'agente dipende dal nucleo: un
  nucleo che contenesse gli agenti li conterrebbe anche nell'agente, e ogni
  agente nuovo cambierebbe il nucleo da cui si compila. Li include il
  front-end, e `main` li passa al nucleo all'avvio.
- *Un `build.rs` nuovo*, nella radice, come quello di `core/`: con la feature
  (`CARGO_FEATURE_EMBEDDED_AGENTS`) legge `target/agents`, o la directory di
  `RSEDIT_AGENTS_DIR`, e scrive in `OUT_DIR` una tabella di nomi e byte con
  `include_bytes!`. Se non trova nessun agente la compilazione fallisce: la CI
  non può pubblicare per sbaglio un editor che non li ha.
- *Dalla memoria.* Il nucleo manda all'altra macchina i byte della tabella,
  senza scriverli sul disco locale.
- *`rsedit --agents`* elenca gli agenti che l'eseguibile porta, con il loro
  hash: la CI lo confronta con i file compilati, come già confronta i dati
  distribuiti.

```rust
// build.rs del crate rsedit
if env::var_os("CARGO_FEATURE_EMBEDDED_AGENTS").is_some() {
    let dir = env::var_os("RSEDIT_AGENTS_DIR").map(PathBuf::from)
        .unwrap_or_else(|| workspace.join("target/agents"));
    println!("cargo::rerun-if-changed={}", dir.display());
    // per ogni SISTEMA-ARCH/rsedit-agent:
    //   ("linux-x86_64", include_bytes!(".../rsedit-agent")),
    // e un errore che lo dice se non ce n'è nessuno
}
```

Chi chiede un agente lo cerca in quest'ordine: nella tabella dell'eseguibile;
in `remote-agent-directory`, per default `agents` nella directory dei dati,
sotto `SISTEMA-ARCH/`; accanto all'eseguibile, solo per il proprio sistema. Se
non lo trova, il messaggio nomina il sistema e l'architettura dell'host e il
comando che costruisce l'agente.

== Compilare per gli altri sistemi <incrociata>

Provato in un container Linux x86_64, con il sostituto dell'agente di @agente:

#ref-table(
  columns: (5.6cm, 2.6cm, 1fr),
  header: ([Target], [Linker], [Risultato]),
  [`x86_64-unknown-linux-musl`], [`rust-lld`], [1,65 MB, statico],
  [`aarch64-unknown-linux-musl`], [`rust-lld`], [1,32 MB, statico; eseguito sotto qemu: legge le directory, usa `regex`, avvia un processo],
  [`aarch64-apple-darwin`], [cargo-zigbuild], [1,21 MB, con la firma ad hoc],
  [`x86_64-apple-darwin`], [cargo-zigbuild], [1,31 MB],
  [`universal2-apple-darwin`], [cargo-zigbuild], [2,54 MB, le due architetture in un file],
  [`x86_64-pc-windows-gnu`], [cargo-zigbuild], [1,41 MB; solo DLL di Windows 10 e seguenti],
)

- *Linux: `rust-lld` e basta.* Rust porta con sé il linker e, per musl, la
  libreria C: `linker = "rust-lld"` per i due target musl, che lo script dà
  con `--config`, e `rustup target add`. Nessun compilatore C, nessun Docker.
  Non in `.cargo/config.toml`: varrebbe anche per l'editor musl della
  release, che chiede `-ldl` e con `rust-lld` non si collega.
- *macOS e Windows: cargo-zigbuild.* Usa Zig come linker, e Zig porta la
  libreria di sistema di macOS e le librerie MinGW di Windows. Senza, macOS
  chiede l'SDK di Apple, cioè un Mac, e Windows una toolchain MinGW. Si
  installa con `pip install cargo-zigbuild`, che porta anche Zig; provati
  cargo-zigbuild 0.24.1 e Zig 0.17.1.
- *Compila, non prova.* Gli eseguibili per macOS e Windows si eseguono solo
  là: la firma arm64 c'è, ma solo un Mac dice se vale. La prova la fanno i
  runner della CI (@ci).
- *Basta all'agente, non all'editor.* L'agente usa la sola libreria standard;
  egui su macOS chiede i framework di Apple, e l'editor per macOS resta da
  compilare su un Mac, come oggi.
- *Uno strumento, non un crate.* `Cargo.toml` non cambia. Le versioni di Zig e
  di cargo-zigbuild però si fissano, perché un aggiornamento non cambi gli
  eseguibili sotto i piedi.
- *Per Windows il target è `-gnu`.* L'agente è un eseguibile a sé; l'editor
  resta `msvc` con `crt-static`, come nella release di oggi.
- *In locale* uno script, `scripts/build-agents.sh`, compila tutti gli agenti
  in `target/agents` e scrive `SHA256SUMS`; poi
  `cargo build --release --features embedded-agents`. Un agente vecchio rimasto
  in `target/agents` non si rompe in silenzio: il saluto dice un'altra
  versione, e l'editor lo dice.

Con lo stesso strumento c'è un guadagno anche per l'editor: il target
`x86_64-unknown-linux-gnu.2.17` ha dato un eseguibile che chiede al più la
glibc 2.16. Se la parte grafica si collegasse così, la release Linux con la
finestra girerebbe anche sulle distribuzioni vecchie, e la variante musl, che
oggi c'è solo per loro e non ha la finestra, potrebbe sparire. Non è provato.

== La CI <ci>

`release.yml` compila già l'editor cinque volte, su Linux, Windows e macOS. Si
aggiunge un job, `agents`, su Ubuntu, che compila tutti gli agenti con
`rust-lld` e cargo-zigbuild e li carica come artefatto; il job `build` lo
aspetta, li scarica in `target/agents` e compila con la feature. Sui runner
macOS e Windows, che ci sono già, il job esegue una volta l'agente del proprio
sistema: è la prova che la compilazione incrociata da sola non dà. Il bit di
esecuzione che gli artefatti perdono non conta: i byte finiscono
nell'eseguibile, e il `chmod` lo fa lo script sull'altra macchina.

```yaml
agents:
  runs-on: ubuntu-22.04
  steps:
    # checkout, Rust con i target, pip install cargo-zigbuild (versione fissata)
    - run: scripts/build-agents.sh   # rust-lld e cargo-zigbuild
    # upload-artifact: name agents, path target/agents
build:
  needs: agents
  steps:
    # download-artifact: name agents, path target/agents
    - run: >-
        cargo build --locked --release --target "$TARGET"
        --bin rsedit --features embedded-agents
```

== Quanto pesano <peso>

I due agenti Linux aggiungono all'eseguibile circa 3 MB; con l'universale per
macOS e quello per Windows circa 7 MB. Se pesasse, ci sono due strade, nessuna
con un crate:

- *Comprimerli* in CI con `gzip`, e decomprimerli sull'altra macchina con
  `gzip -dc` dopo `dd`: circa la metà. Quasi ogni sistema ha `gzip`; Windows
  no, e il suo agente resterebbe com'è.
- *Portare dentro solo quelli Linux*, e far scaricare gli altri alla macchina
  remota dalla release, come fa VS Code. Lo script usa `curl` o `wget`
  (`Invoke-WebRequest` su Windows) e controlla lo SHA-256 con `sha256sum`,
  `shasum -a 256` o `Get-FileHash`, contro quello che l'editor porta da
  `SHA256SUMS`: l'editor non diventa un client HTTP. Serve internet sull'altra
  macchina; senza, l'editor manda l'agente che trova in
  `remote-agent-directory`.

La prima versione li porta tutti, senza compressione: è la più semplice, e
funziona senza internet.

// ===========================================================================
= Le domande di ssh <askpass>
// ===========================================================================

ssh fa domande: la password, la passphrase di una chiave, un codice monouso,
e la prima volta se fidarsi della chiave dell'host. Con un terminale le fa lì;
l'editor non gliene dà uno, e ssh le fa attraverso il programma di
`SSH_ASKPASS`. Provato con OpenSSH 9.6:

- senza un terminale di controllo e con `SSH_ASKPASS_REQUIRE=force`, ssh chiede
  attraverso il programma sia la chiave dell'host sia la password, con la
  domanda intera nel primo argomento;
- `SSH_ASKPASS_PROMPT` non è impostata per nessuna delle due: il sorgente di
  OpenSSH la mette solo per altre domande, `confirm` per le richieste di
  conferma (una chiave aggiunta con `ssh-add -c`, un master con
  `ControlMaster=ask`) e `none` per gli avvisi, come «tocca la chiave di
  sicurezza». La domanda si riconosce quindi dal testo: una che finisce con
  `(yes/no/[fingerprint])? `, o che comincia con
  `Please type 'yes', 'no' or the fingerprint`, è un sì o no da mostrare
  intero, impronta compresa, con una risposta in chiaro; `none` è un
  messaggio; le altre sono segreti;
- il programma eredita lo stdin di ssh, che è la pipe del protocollo: non deve
  leggerlo, o ruberebbe byte all'agente.

#figure(
  canvas(height: 6.4cm)[
    #lane(1.5cm, 0cm, 6.3cm, [`ssh`], w: 2.0cm)
    #lane(5.4cm, 0cm, 6.3cm, [`rsedit` (askpass)], w: 3.0cm)
    #lane(9.6cm, 0cm, 6.3cm, [thread `askpass`], fill: accent.lighten(85%), w: 2.8cm)
    #lane(13.9cm, 0cm, 6.3cm, [thread dei comandi], fill: accent.lighten(85%), w: 3.2cm)

    #msg(1.5cm, 5.4cm, 1.25cm, [la domanda in `argv[1]`])
    #msg(5.4cm, 9.6cm, 1.85cm, [la domanda, sul socket])
    #msg(9.6cm, 13.9cm, 2.45cm, [callback dovuta])
    #self-msg(13.9cm, 2.8cm, [prompt], reach: 0.45cm)
    #msg(13.9cm, 9.6cm, 3.75cm, [i byte del `Secret`], dash: "dashed")
    #msg(9.6cm, 5.4cm, 4.35cm, [i byte], dash: "dashed")
    #msg(5.4cm, 1.5cm, 4.95cm, [stdout, uscita 0], dash: "dashed")
    #seq-note(5.0cm, 5.45cm)[il segreto non diventa una stringa Lisp; l'helper non tocca lo stdin]
  ],
  caption: [Una password chiesta da ssh. Il prompt è `read-passwd`, o `yes-or-no-p` per la chiave di un host.],
)

- *Il programma è l'editor stesso.* `SSH_ASKPASS` è `current_exe()`, e `main`
  guarda `RSEDIT_ASKPASS` prima di ogni altra cosa: senza terminale né
  finestra si connette al socket, manda la domanda e il suo genere, stampa la
  risposta ed esce con 0; con 1 se la domanda è stata rifiutata, e ssh prova
  un altro metodo o si arrende.
- *Il socket* è un `UnixListener` della libreria standard, `askpass-PID`,
  nella directory dei socket dell'editor: `$XDG_RUNTIME_DIR/rsedit/`, o
  `/tmp/rsedit-UID/` se la variabile manca, `0700`, con il proprietario e i
  permessi controllati; è la stessa delle sessioni (@schermo-come). Il
  percorso di un socket Unix ha un limite, 108 byte su Linux (provato: ssh
  rifiuta un `ControlPath` più lungo), e per questo i nomi sono corti.
- *Il thread `askpass`*, un thread dedicato del WorkManager, accetta, legge la
  domanda e lascia una callback dovuta. La callback apre `read-passwd` con una
  richiesta la cui risposta scrive i byte nel socket, come `process-send-password`
  li scrive nell'input di un processo #manuale("password"), o `yes-or-no-p`
  con la domanda intera. Se un altro prompt è aperto, un messaggio dice quale
  host chiede, e la callback riprova quando il prompt si chiude: `sshd` concede
  `LoginGraceTime`, 120 s per default, per rispondere.
- *La cache.* La `PasswordCache` che c'è, con la chiave `ssh:UTENTE@HOST` e
  `password-cache-expiry`: una riconnessione poco dopo non chiede di nuovo.
  Solo le domande che finiscono con `password: `; passphrase e codici
  monouso mai.
- *OpenSSH prima della 8.4*, senza `SSH_ASKPASS_REQUIRE`, usa il programma solo
  se `DISPLAY` è impostata: l'editor la imposta se manca, a un valore che non
  nomina niente, e `ForwardX11=no`.
- *Chi non vuole domande* imposta `remote-batch`: `BatchMode=yes`, e una
  connessione che avrebbe chiesto fallisce dicendo perché.

// ===========================================================================
= I file <file>
// ===========================================================================

#ref-table(
  columns: (4.6cm, 3.0cm, 1fr),
  header: ([Primitiva], [Richiesta], [Giri, a memoria fredda / calda]),
  [`find-file`, `find-file-async`], [`Read`], [1 più i byte],
  [`save-buffer`, `write-file`, e le varianti asincrone], [`Write`], [1 più i byte],
  [`revert-buffer` e la variante asincrona], [`Read`], [1 più i byte],
  [il watcher, `auto-revert-mode`], [`Watch`, una volta], [0 a ogni turno: arrivano gli `Event`],
  [`list-dir`, dired, `file-name-completions`], [`List`], [1 / 0],
  [`file-exists-p`, `file-directory-p`, `cd`], [`Stat`], [1 / 0],
  [`delete-file`, `rename-file`, `copy-file` sulla stessa macchina], [una per ciascuna], [1],
  [`copy-file` tra due macchine], [`Read`, `Write`], [2, e i byte due volte],
  [`read-file-to-string`], [`Read`], [1 più i byte],
  [le copie di recupero], [nessuna], [0: sono locali],
)

- *Le stesse strade.* `find-file-async`, `save-buffer-async` e le altre usano
  `start_file_io` come oggi; il lavoro chiama `Host` invece del disco. Il
  thread dedicato aspetta la risposta su una variabile di condizione: non
  costa nulla, e le corsie ne limitano il numero per host.
- *La scrittura.* `Write` porta il timbro che il buffer ha registrato, e
  l'agente esegue `write_checked`: il controllo prima del temporaneo, quello
  subito prima del rename, la scrittura sul posto attraverso un link o per un
  file di un altro proprietario. Gli istanti confrontati sono dell'orologio
  della macchina remota, e tra il controllo e il rename non c'è la rete.
- *Le codifiche* restano dell'editor: l'agente muove byte, e `decode`,
  `encode`, i fine riga e il rifiuto di un carattere che la codifica non ha
  sono quelli di un file locale.
- *La memoria breve.* Ogni connessione tiene le risposte di `Stat` e di `List`
  per `remote-cache-ttl` secondi, 2 per default. Ciò che l'editor stesso fa a un
  percorso --- scriverlo, cancellarlo, rinominarlo, creare una directory ---
  dimentica quel percorso e la sua directory; `remote-forget-cache` dimentica
  il resto, e eshell la chiama dopo ogni riga mandata (@eshell). Il
  completamento dei nomi, che elenca una directory a ogni tasto, fa un giro
  al primo tasto e nessuno ai seguenti.
- *Le domande sincrone* --- `file-directory-p` in un ciclo di dired, `cd` ---
  aspettano al più `remote-timeout` secondi, 2 per default, sul thread dei
  comandi; una connessione `unresponsive` risponde subito con un errore, e una
  non aperta non si aspetta (@vita). Un modulo che percorre molti file remoti
  usa le domande che rispondono per molti: `list-dir` dà già i generi.
- *La sorveglianza.* Il watcher, per un buffer remoto, non fa una `stat` sulla
  rete a ogni turno: registra una volta `Watch`, e il suo turno legge l'ultimo
  `Event` arrivato. La decisione --- ricaricare, o segnare `stale` --- è quella
  di `store_file_check`.
- *Un file grande* arriva a pezzi di 16 KiB nella coda del grosso, e il buffer
  nasce quando la lettura è finita, come oggi.
- *I file recenti e i posti* tengono i nomi remoti come gli altri: la memoria
  tra un avvio e l'altro non legge il disco, e all'avvio non si apre nessuna
  connessione. `M-g r` la apre quando si sceglie il file.

// ===========================================================================
= I processi <processi>
// ===========================================================================

Un processo parte sulla macchina della directory corrente, come un nome
relativo si legge lì: `process-start`, `shell-command-start` e
`shell-command-to-string`. La directory di `with-directory` vince su quella del
buffer, come per i nomi, ed è il modo di tenere locale un processo che deve
esserlo. Il solo che lo deve, tra i moduli distribuiti, è `manpage`: il suo
`man` cerca le pagine dell'editor nella directory dei dati, che è locale, e la
chiamata si avvolge in `with-directory` su quella directory.

- *Sull'altra macchina.* `process-start` manda gli argomenti come sono, senza
  shell; un comando di shell è `/bin/sh -c COMANDO`, qualunque sia il sistema
  locale. L'agente avvia in una sessione propria i processi dialoganti e in un
  gruppo proprio i comandi di shell, con una pipe sola per stdout e stderr
  quando lo si chiede: le stesse scelte di oggi.
- *L'ambiente* è quello di login della macchina remota (@agente), con sopra le
  variabili di `:environment`. Ciò che `setenv` ha cambiato nell'editor resta
  dell'editor: è il suo ambiente, e il suo `PATH` o la sua `HOME` non vogliono
  dire niente su un'altra macchina.
- *Nell'editor non cambia quasi niente.* `converse` resta com'è: il suo
  `output` è un `ChannelReader`, che implementa `Read` e concede la finestra
  quando i byte sono letti, e il suo `input` un `ChannelWriter`. Il taglio in
  pezzi, righe o messaggi, la coda limitata e le consegne di `tick` sono gli
  stessi. `Process` diventa un'enumerazione con un caso remoto: `stop_process`,
  `signal` e `reap` mandano `Stop`, `Signal` e ricevono `Exit`. I thread sono
  quelli di un processo locale, non uno di più.
- *La fine.* `Exit` dà `Status::Exited` o `Status::Killed`; una connessione
  caduta dà uno stato nuovo, `Status::Lost`, che `process-status` dice `lost` e
  che eshell scrive `--- connection lost ---`.
- *Le password.* `process-send-password` mette i byte del segreto in una
  cornice `Data` senza farne una stringa; ssh li cifra.

#figure(
  canvas(height: 5.4cm)[
    #group(0.1cm, 0.35cm, 5.3cm, 4.75cm, [macchina remota])
    #group(6.2cm, 0.35cm, 9.9cm, 4.75cm, [rsedit])

    #node(2.75cm, 1.2cm, 4.6cm, 0.75cm, [programma: stdin, stdout, stderr])
    #node(2.75cm, 2.75cm, 4.6cm, 1.0cm, [agente: legge al più la finestra, \ scrive ciò che arriva], fill: accent.lighten(85%))
    #carrow((2.2cm, 2.25cm), (2.2cm, 1.58cm))
    #carrow((3.3cm, 1.58cm), (3.3cm, 2.25cm))

    #node(8.4cm, 1.2cm, 3.8cm, 0.75cm, [thread `ssh HOST`: smista], fill: accent.lighten(85%))
    #node(8.4cm, 2.75cm, 3.8cm, 0.9cm, [`ChannelReader` \ concede la finestra], fill: paper)
    #node(13.45cm, 2.75cm, 4.7cm, 0.9cm, [thread `NOME`: `read_output`, \ lo stesso di un processo locale], fill: accent.lighten(85%))
    #node(13.45cm, 1.2cm, 4.7cm, 0.75cm, [`Exchange` → `tick` → la funzione], fill: paper)
    #node(13.45cm, 4.35cm, 4.7cm, 0.75cm, [thread `NOME input`: `ChannelWriter`], fill: accent.lighten(85%))
    #node(8.4cm, 4.35cm, 3.8cm, 0.75cm, [thread `ssh HOST out`], fill: accent.lighten(85%))

    #carrow((5.05cm, 2.5cm), (6.5cm, 1.4cm), label: [`Data`], dx: -0.2cm, dy: -0.32cm)
    #carrow((8.4cm, 1.58cm), (8.4cm, 2.3cm))
    #carrow((10.3cm, 2.75cm), (11.1cm, 2.75cm))
    #carrow((13.45cm, 2.3cm), (13.45cm, 1.58cm))
    #carrow((11.1cm, 4.35cm), (10.3cm, 4.35cm))
    #carrow((6.5cm, 4.25cm), (5.05cm, 3.05cm), label: [`Data`, `Window`], dx: 1.05cm, dy: -0.05cm)
  ],
  caption: [
    Un processo remoto. Ciò che il thread `NOME` non prende non torna come
    finestra: l'agente smette di leggere, e il programma aspetta, come in
    locale.
  ],
)

// ===========================================================================
= eshell remoto <eshell>
// ===========================================================================

`M-x eshell` in un buffer di `dev` apre una shell su `dev`: `eshell--launch`
chiama `process-start` nella directory del buffer, e il resto del modulo ---
il marcatore, i filtri, la OSC 7, le password, la storia --- non sa che la
shell è lontana. Cambiano sette punti, che oggi chiedono alla macchina locale
ciò che va chiesto alla macchina della shell:

#ref-table(
  columns: (4.8cm, 1fr),
  header: ([Funzione], [Il cambiamento]),
  [`eshell--default-shell`], [`(getenv "SHELL")` → `(host-getenv "SHELL")`: la shell di login dell'altra macchina.],
  [`eshell--windows-p`], [`(path-separator)` → `(eq (host-system-type) 'windows-nt)`: da Windows, una macchina Linux ha bash o sh, non cmd.],
  [`eshell--directory`], [Il percorso della OSC 7 prende il prefisso della directory del buffer, `(file-remote-p (working-directory))` (@nomi): il nome dell'host nell'URI è quello che la macchina dà a se stessa, che può non essere l'alias.],
  [`eshell--path-commands`], [`(host-executables)`, una richiesta. Anche in locale la primitiva sostituisce il giro in Lisp, che con 2 900 programmi costa 50 ms a ogni Tab.],
  [`eshell--variables`], [`(getenv-names)` → `(host-getenv-names)`.],
  [`eshell--ssh-hosts`], [La configurazione di ssh dell'altra macchina: i nomi con il prefisso della directory del buffer, e la lettura in `remote.lisp` (@nomi).],
  [`eshell-send-input`], [Dopo ogni riga mandata, `(remote-forget-cache (working-directory))`: il comando può aver creato o tolto file, e il completamento deve vederlo.],
)

Le primitive nuove rispondono per la macchina della directory corrente: in
locale con il processo dell'editor, in remoto con il saluto e l'ambiente di
login dell'agente. `host-system-type` dà i valori di `system-type` di Emacs:
`gnu/linux`, `darwin`, `berkeley-unix`, `windows-nt`.

Le password chieste dalla shell remota (`sudo -S`) funzionano come in locale,
e i limiti sono quelli di eshell: pipe, non un terminale
#manuale("shell-senza-terminale").

// ===========================================================================
= Il server di un linguaggio <lsp>
// ===========================================================================

Qui sta il guadagno più grande. Il server gira sull'altra macchina, accanto ai
file: legge il progetto alla velocità di quel disco, e sulla rete passano solo
i messaggi JSON, che nessuno ricodifica. Il modulo `lsp` cambia in quattro
punti:

+ *Il server sa il suo prefisso*: `(put server 'prefix (file-remote-p root))`,
  quando nasce. Il suo nome contiene la radice, e quindi il prefisso: due
  server della stessa voce su due macchine non si confondono.
+ *`lsp--uri` toglie il prefisso*: l'URI di `/ssh:dev:/home/leo/a.rs` è
  `file:///home/leo/a.rs`, il nome che il server vede sul suo disco.
+ *`lsp--file` lo rimette*: un URI che arriva da un server è un nome della sua
  macchina. `lsp--file` riceve il server, o legge il prefisso che
  `lsp--deliver` lega mentre consegna.
+ *Una connessione caduta non è una caduta del server.* Una consegna `exit`
  con lo stato `lost` fa il server `dead` senza contare per
  `lsp-restart-limit`; riparte con il prossimo documento, o con
  `lsp-restart`, quando la connessione è tornata. Altrimenti una rete che va e
  viene esaurirebbe i riavvii di un server che non ha nessun difetto.

Il resto c'è già: `with-directory` sulla radice fa partire il server là;
`messages` taglia i messaggi nell'editor, dai byte del canale; `processId` è
già null; la radice viene da `project-root`, che è una richiesta `Locate`; le
segnalazioni si depositano con il nome remoto del file; la definizione apre un
file remoto con `find-file`. Il programma di una voce di `lsp-servers` si
cerca nel `PATH` di login dell'altra macchina. Una richiesta costa un giro più
il tempo del server; un `didChange` per comando che scrive è una cornice
piccola nella coda interattiva.

// ===========================================================================
= Progetti, ricerche e indici <progetti>
// ===========================================================================

- *La risalita.* `locate-dominating-file` manda `Locate`: un giro, invece di
  una `stat` per ogni antenato e per ogni nome, che sei livelli e tre nomi
  farebbero diciotto. La memoria delle risposte e la scadenza di
  `locate-dominating-file-timeout`, un quarto di secondo, restano: un host lento
  risponde `timeout`, e la risalita registra più tardi, come per un disco
  lento.
- *L'indice.* `file-index` manda `Index` con le stesse `Rules`; la visita
  gira alla velocità del disco remoto, e i blocchi arrivano come arrivano oggi
  a `show`, sicché la lista cresce mentre si visita.
- *La ricerca.* `grep--scan` manda `Grep`: sulla rete passano solo le righe
  trovate, con il file e la posizione. Il pattern è lo stesso `Pattern`, con
  lo stesso crate `regex`, e i file binari si saltano con lo stesso
  `looks_binary`: la stessa ricerca dà le stesse righe in locale e in remoto.
- *La compilazione* è un comando di shell remoto; i nomi che il compilatore
  stampa si leggono nella directory dell'output, che è remota, e un nome
  assoluto prende il prefisso con `on_host_of`.

// ===========================================================================
= Il taglio allo schermo <schermo>
// ===========================================================================

I capitoli precedenti tagliano l'editor al disco: il testo, i buffer e il Lisp
restano qui, e passano dall'agente solo i file e i processi. Si può tagliare
anche allo schermo. Un rsedit senza terminale né finestra gira sull'altra
macchina con tutto dentro, buffer, Lisp, shell e server dei linguaggi, e un
rsedit locale manda i tasti e disegna le fotografie che riceve. È lo stesso
eseguibile nei due ruoli, server e client.

rsedit si presta a questo taglio più della maggior parte degli editor, perché
`rsedit_core` è già senza testa #manuale("panoramica-editor"). Un front-end
gli chiede poche cose, e quelle poche sono il protocollo intero:

#ref-table(
  columns: (5.6cm, 1fr),
  header: ([Chiamata], [Sul filo]),
  [`handle_key_event`, `handle_paste`, `handle_mouse_event`, `resize`], [eventi dal client al server],
  [`snapshot`, con `next_redraw_in`, `drag_scroll_in`, `tick` e `on_background_change`], [il server decide quando comporre una fotografia, e la manda],
  [`menu_bar`, `context_menu`, `run_menu_item`, `run_named_command`], [domande e risposte dei menu],
  [`is_running`, `request_quit`], [la fine della sessione, la chiusura della finestra],
)

`FrameSnapshot` è già un valore che basta a se stesso: non tiene lock né
riferimenti dentro l'editor, e `layering_tests` controlla che `ui/` non nomini
`editor/`. Porta anche gli appunti (`clipboard`) e il menu da aprire (`menu`),
che così arrivano al client: una sessione remota scrive negli appunti della
macchina locale.

#figure(
  canvas(height: 4.9cm)[
    #group(0.1cm, 0.35cm, 6.5cm, 4.3cm, [macchina locale])
    #group(7.3cm, 0.35cm, 8.8cm, 4.3cm, [macchina remota])

    #node(3.35cm, 1.3cm, 5.8cm, 0.95cm, [`rsedit --attach dev:lavoro` \ TUI o finestra: disegna e manda i tasti], fill: accent.lighten(85%))
    #node(3.35cm, 3.1cm, 3.4cm, 0.8cm, [processo `ssh`])
    #node(11.7cm, 1.3cm, 8.0cm, 0.95cm, [`rsedit --server lavoro` \ `EditorState`, Lisp, buffer, shell, server LSP], fill: paper)
    #node(10.0cm, 3.1cm, 5.0cm, 0.8cm, [`rsedit --attach-stdio lavoro`])
    #node(14.3cm, 3.1cm, 3.2cm, 0.8cm, [disco e processi])

    #carrow((2.6cm, 1.78cm), (2.6cm, 2.7cm), label: [eventi], dx: -0.55cm)
    #carrow((4.1cm, 2.7cm), (4.1cm, 1.78cm), label: [fotografie], dx: 0.8cm)
    #carrow((5.05cm, 3.1cm), (7.5cm, 3.1cm), label: [TCP, cifrato], dy: -0.27cm)
    #carrow((10.0cm, 2.7cm), (10.0cm, 1.78cm), label: [socket Unix], dx: 0.85cm)
    #carrow((14.3cm, 1.78cm), (14.3cm, 2.7cm))
    #note(7.6cm, 3.75cm)[il server resta quando il client se ne va; \ un altro client si attacca allo stesso socket]
  ],
  caption: [
    Il taglio allo schermo. Il client non ha un `EditorState`: disegna con
    `render.rs` o `paint.rs`. Il ponte che ssh avvia passa i byte tra il canale
    e il socket della sessione. In azzurro ciò che l'utente vede.
  ],
)

== Le misure <schermo-misure>

Misurato con rsedit release nel terminale, in uno pseudoterminale, su un file
di 1 154 righe: i byte che la TUI scrive per ogni azione, e il tempo dal tasto al
primo byte. Il terminale manda già solo ciò che cambia; una fotografia
strutturata con le differenze per riga sarebbe dello stesso ordine.

#ref-table(
  columns: (6.4cm, 2.6cm, 2.6cm, 1fr),
  header: ([Azione], [120 × 40], [200 × 60], [Note]),
  [un carattere scritto], [0,7 KB], [0,9 KB], [la riga, la riga di stato],
  [una riga in giù (`C-n`)], [0,2 KB], [0,3 KB], [],
  [una schermata (`C-v`)], [7,0 KB], [15,4 KB], [],
  [una ricerca (`C-s`), con le corrispondenze evidenziate], [8,3 KB], [12,8 KB], [],
  [lo schermo intero, all'avvio], [17,6 KB], [37,9 KB], [],
  [tempo dell'editor per tasto], [1,2--1,4 ms], [1,4--1,9 ms], [dal tasto al primo byte],
)

La banda non è il problema: a 1 Mbit/s un carattere passa in meno di 10 ms, e
uno schermo intero di 200 × 60 in un terzo di secondo. Il problema è il
ritardo: l'eco di un tasto costa un giro di rete più circa 1,5 ms. Su una rete
locale, una VM, WSL o un container non si sente; a 30--50 ms si nota; oltre i
100 ms disturba. Nel taglio al disco un tasto non aspetta mai la rete.

L'eseguibile che fa da server è l'editor intero: 5,7 MB per un sostituto senza
finestra né terminale (nucleo, interprete, dati), 11,4 MB l'editor completo,
contro 1,2--1,7 MB dell'agente. L'editor completo può fare da server su una
macchina senza grafica: al caricamento chiede solo libc, libm e libgcc_s, e le
librerie della finestra le apre quando apre una finestra (verificato con
`ldd`). Conta però la versione della glibc, come per l'agente: la variante musl
della release, che oggi c'è per le distribuzioni vecchie e non ha la finestra,
è il server ideale.

== Come funziona <schermo-come>

- *Il server* è un terzo front-end, `src/server/`, accanto a `tui/` e `gui/`:
  `rsedit --server NOME` crea l'editor come gli altri, con `create_global_env`,
  ma non apre un terminale né una finestra. Il suo ciclo è quello di
  `tui_main`, con gli eventi che vengono dai client invece che dal terminale.
  Vive senza client, e finisce quando l'editor finisce (`quit`), con le domande
  sui buffer da salvare fatte al client attaccato. `--server` si decide in
  `main` prima di guardare se lo stdin è un terminale, perché oggi uno stdin
  che non lo è sceglie la finestra.
- *Il socket.* Ogni sessione ha un socket Unix con il suo nome nella
  directory dei socket dell'editor, la stessa del ponte delle password
  (@askpass): `$XDG_RUNTIME_DIR/rsedit/` o `/tmp/rsedit-UID/`, `0700`, che
  `app_dir` trova come le altre directory dell'editor (`AppDir::Runtime`). Il
  percorso di un socket ha un limite di 108 byte, e i nomi sono corti. Solo
  l'utente si attacca, e da un'altra macchina ci si arriva con ssh. Nessuna
  porta TCP.
- *Il ponte.* `rsedit --attach-stdio NOME` è ciò che ssh esegue sull'altra
  macchina: passa i byte tra lo stdin e lo stdout del canale e il socket della
  sessione, e se la sessione non c'è avvia il server in una sessione di sistema
  propria (`in_own_session`), che sopravvive a ssh. È ciò che fa
  `tmux attach` attraverso ssh.
- *Il client.* `rsedit --attach [HOST:]NOME`, nel terminale o con `--gui`, non
  crea un `EditorState`: manda gli eventi, disegna le fotografie con il
  `render.rs` della TUI o il `paint.rs` della finestra, chiede i menu al
  server, e mette negli appunti locali ciò che la fotografia porta in
  `clipboard`. Con un HOST avvia ssh con le opzioni di @aprire. Nel terminale,
  ssh chiede la password sul terminale prima che il client prenda lo schermo;
  nella finestra servono chiavi o l'agente delle chiavi (@domande).
- *Le fotografie sul filo.* `FrameSnapshot` e gli eventi si scrivono con i campi
  di `wire/`, in un modulo `screen/` che sta nella mappa dopo `ui/`. Si manda la
  differenza per riga rispetto all'ultima fotografia che quel client ha
  confermato, e il tema solo quando cambia.
- *Sempre l'ultima fotografia.* Per ogni client al più una fotografia è in
  volo. Se il client è indietro, il server non accoda le fotografie intermedie:
  quando la conferma arriva manda lo stato di adesso. Su una rete lenta lo
  schermo salta degli stati, ma non accumula ritardo. Gli eventi del client,
  invece, non si perdono mai.
- *Più client.* Si attaccano alla stessa sessione e vedono la stessa
  fotografia. La dimensione della sessione è quella del client che ha scritto
  per ultimo; gli altri disegnano la fotografia tagliata o con un margine.
- *Le versioni.* Il server resta vivo mentre il client si aggiorna, e i due
  possono essere di versioni diverse: il contrario dell'agente, che si
  sostituisce a ogni connessione. Il saluto dice la versione del protocollo
  dello schermo, che è piccolo e cambia di rado. Un client che non lo parla
  dice quale versione ha la sessione, e non si attacca.
- *Dove si prende il server.* rsedit va installato sull'altra macchina: con
  5,7--11,4 MB per piattaforma non si porta dentro l'eseguibile come gli
  agenti. Se manca e il sistema è lo stesso, il client copia se stesso
  (`current_exe`) con lo script di @aprire; altrimenti dice che cosa
  installare, o lo fa scaricare dalla release come in @peso.
- *La configurazione* è quella della macchina remota: `init.lisp`, plugin, temi,
  storia e file recenti di là.

== Insieme al taglio al disco <schermo-insieme>

I due tagli non si escludono, e condividono quasi tutto ciò che sta sotto:
l'`ssh` di sistema con le sue opzioni, le cornici e i campi di `wire/`, le
regole del socket, le compilazioni della release. Un rsedit locale può aprire
file remoti con il taglio al disco e, in un'altra finestra, attaccarsi a una
sessione remota.

#ref-table(
  columns: (4.6cm, 1fr, 1fr),
  header: ([], [Al disco], [Allo schermo]),
  [un tasto], [nessun giro di rete], [un giro, più circa 1,5 ms],
  [aprire, salvare, cercare], [un giro, più i byte del file], [nessuna rete: passa solo lo schermo],
  [il nucleo e i moduli], [le fasi 0--7: primitive, nomi, eshell e lsp toccati], [sei passi, un front-end nuovo, nessun modulo toccato],
  [una rete che cade], [la connessione si riapre; shell e server LSP ripartono], [la sessione resta: buffer, shell, server LSP, compilazioni],
  [file locali e remoti insieme], [sì, nella stessa sessione], [no: due sessioni],
  [configurazione e storia], [quelle locali], [quelle della macchina remota],
  [sull'altra macchina], [l'agente, 1,2--1,7 MB, installato dall'editor], [rsedit, 5,7--11,4 MB, installato],
  [versioni diverse], [l'agente si sostituisce], [il protocollo dello schermo resta compatibile],
)

Il taglio al disco serve sulle reti lente e quando si lavora su file locali e
remoti insieme; il taglio allo schermo sulle reti vicine e per riprendere una
sessione. Le fasi del secondo sono in @fasi.

// ===========================================================================
= Le prestazioni <prestazioni>
// ===========================================================================

Misurato su un `sshd` locale, OpenSSH 9.6, chiavi ed25519. Il loopback toglie
la rete: ciò che resta è il costo di ssh. Su una rete vera si aggiunge un
ritardo per ogni giro, e tre o quattro per aprire una sessione.

#ref-table(
  columns: (7.2cm, 2.2cm, 1fr),
  header: ([Misura], [Valore], [Note]),
  [aprire una sessione, con l'autenticazione], [0,20 s], [processo `ssh` nuovo, handshake, chiave],
  [aprirla attraverso il master dell'utente], [0,011 s], [`ControlMaster=no` lo usa],
  [un messaggio piccolo, andata e ritorno, su una sessione aperta], [0,11 ms], [la media di 2 000],
  [un messaggio, in fila con altri 2 000], [0,5 µs], [ciò che costa senza aspettare la risposta],
  [ricevere 1,5 MB con `dd bs=1`], [0,7 s], [contro 0,2 con `cat`; una volta per versione],
  [`ssh -G`, la chiave della connessione], [6 ms], [senza rete],
  [la fine del client vista dall'altra parte], [2 ms], [`KILL` a ssh],
  [l'agente], [1,2--1,7 MB], [il sostituto descritto in @agente, per sistema in @incrociata],
)

Ciò che ne segue: un messaggio su una sessione aperta costa mille volte meno
che aprirne una, e cento volte meno che passare da un master. Il progetto
quindi tiene la sessione, manda le richieste una dietro l'altra, e fa
dall'altra parte ciò che chiederebbe molti giri. Il confronto, in giri di
rete:

#ref-table(
  columns: (5.0cm, 2.4cm, 3.6cm, 1fr),
  header: ([Operazione], [Qui], [Un comando per operazione], [SFTP]),
  [aprire un file], [1], [1, più la sessione], [3 o più: apri, leggi, chiudi],
  [salvarlo, con il controllo del timbro], [1], [2 o 3], [5 o più, e il controllo con la rete in mezzo],
  [risalire sei livelli cercando tre nomi], [1], [1 con uno script, o 18], [18],
  [elencare 50 000 file di un progetto], [1, a blocchi], [1, con `find`], [uno per directory],
  [cercare in un progetto], [1, solo le righe trovate], [1, con `grep`, che legge le regex a modo suo], [ogni file attraversa la rete],
  [il tasto dopo il primo nel completamento], [0], [1], [1],
)

Le contromisure, in breve: una sessione sola (nessun handshake per
operazione); le richieste in fila (nessuna attesa tra una e l'altra); le
operazioni fatte dall'altra parte (un giro); una memoria breve per ciò che è
sincrono; nessun ricodificare (binario, niente base64, i messaggi LSP passano
come byte e si tagliano una volta sola, nell'editor); la precedenza delle
cornici piccole e una finestra del grosso pari al prodotto banda per ritardo;
nessun thread in più, nell'editor, per un processo remoto. Dove resterà lento:
una domanda sincrona senza memoria costa un giro sul thread dei comandi, e un
ciclo che ne fa cento su una rete da 50 ms ferma l'editor cinque secondi. Le
domande per molti file esistono per questo.

Il taglio allo schermo rovescia i conti: nessuna operazione attraversa la
rete, e ogni tasto ne paga un giro (@schermo-misure).

// ===========================================================================
= La sicurezza <sicurezza>
// ===========================================================================

- *Nessuna porta aperta.* L'agente parla solo sullo stdin e sullo stdout di
  una sessione che ssh ha già autenticato. Non c'è un server in ascolto
  sull'altra macchina, né un gettone da proteggere.
- *Le chiavi degli host sono di OpenSSH.* L'editor non passa mai
  `StrictHostKeyChecking=no`: la domanda della prima volta si mostra intera,
  con l'impronta, e una chiave cambiata fa fallire ssh, con il suo avviso nel
  messaggio.
- *Le password* vanno dal prompt al socket del ponte come byte di un
  `Secret`, senza diventare stringhe Lisp; la cache scade come per ogni altra
  password; il socket sta in una directory `0700`.
- *Niente inoltri.* Né l'agente di ssh, né X11, né le porte di
  `~/.ssh/config`.
- *L'agente installato* sta in una directory `0700` che porta la versione, si
  scrive con un temporaneo e un `mv`, e il saluto ne dice l'hash: un agente
  diverso da quello dell'editor, rovinato o di un'altra compilazione, si
  sostituisce prima di ogni richiesta. Gira con l'utente della sessione, come
  qualunque comando che quell'utente potrebbe dare.
- *Niente orfani.* Alla fine dello stdin, o di un minuto senza battito,
  l'agente ferma tutti i suoi processi.
- *Gli agenti vengono dall'eseguibile.* Nessun download nella prima versione:
  ciò che arriva sull'altra macchina è ciò che l'utente ha installato. Se un
  giorno la macchina remota li scaricasse dalla release (@peso), lo SHA-256 che
  controlla viene dall'editor, non dal posto da cui scarica.

// ===========================================================================
= I crate <crate>
// ===========================================================================

Nessuno nuovo. `Cargo.lock` cambia solo per il nuovo membro del workspace.

#ref-table(
  columns: (4.6cm, 1fr),
  header: ([Parte], [Con che cosa]),
  [cifratura, autenticazione, chiavi, `ProxyJump`], [OpenSSH del sistema, che c'è su Linux, macOS, i BSD e Windows 10 e seguenti],
  [protocollo], [`wire/`, a mano: interi little-endian e lunghezze],
  [thread, pipe, processi, socket del ponte], [la libreria standard: `std::process`, `std::io::pipe`, `std::os::unix::net`, `std::sync`],
  [ricerca nei file dell'agente], [`regex`, che il nucleo usa già: lo stesso crate e la stessa versione, quindi lo stesso significato dei pattern],
  [sessione, gruppi, segnali], [ciò che `child_process.rs` fa già: `setsid` con un `extern "C"` e `kill` della shell],
  [gli agenti per gli altri sistemi], [strumenti della compilazione, non crate del progetto: `rust-lld`, che Rust porta con sé, per Linux; cargo-zigbuild e Zig per macOS e Windows (@incrociata)],
  [il taglio allo schermo], [`std::os::unix::net` per il socket delle sessioni, i campi di `wire/` per le fotografie; il disegno è quello di crossterm ed egui, che l'editor ha già],
)

Le alternative scartate sono in @decisioni; quella che contava di più è un SSH
scritto in Rust, che porta decine di crate.

// ===========================================================================
= Ciò che il Lisp vede <superficie>
// ===========================================================================

Tutto il resto è il significato nuovo di ciò che c'è: le primitive dei file e
dei processi accettano un nome remoto, o una directory remota, senza argomenti
nuovi. I nomi nuovi avranno la loro pagina, `remote`.

#ref-table(
  columns: (6.2cm, 1fr),
  header: ([Nome], [Che cosa]),
  [`(file-remote-p NOME &optional PARTE)`], [nil per un nome locale; il prefisso, o una sua parte, per uno remoto, come in Emacs],
  [`(file-local-name NOME)`], [il percorso sulla sua macchina, senza il prefisso],
  [`(host-system-type)`], [il `system-type` della macchina della directory corrente],
  [`(host-getenv NOME)`, `(host-getenv-names)`], [l'ambiente che i processi avviati qui ricevono],
  [`(host-executables)`], [i nomi dei programmi del `PATH` di quella macchina],
  [`(remote-connect NOME &optional AFTER)`], [apre la connessione di NOME senza aspettarla; AFTER riceve t o nil],
  [`(remote-connections)`], [le connessioni: prefisso, stato, ritardo, byte, processi],
  [`(remote-disconnect NOME)`], [chiude la connessione di NOME],
  [`(remote-forget-cache &optional NOME)`], [dimentica le risposte tenute, di NOME o di tutto],
  [`remote-list`], [comando: le connessioni in un buffer, con `d` per chiuderne una],
  [`remote-ssh-program`, `remote-ssh-options`], [il programma ssh e le opzioni in più],
  [`remote-batch`], [non chiedere mai: `BatchMode=yes`],
  [`remote-timeout`], [quanto aspetta una domanda sincrona: 2 s],
  [`remote-cache-ttl`], [quanto vale una risposta tenuta: 2 s],
  [`remote-idle-timeout`], [dopo quanti secondi senza uso una connessione si chiude: 600, nil mai],
  [`remote-agent-directory`], [dove l'editor cerca gli agenti che non porta con sé],
  [`remote-host-systems`], [il sistema di un host, detto prima: risparmia il primo tentativo con una macchina Windows],
)

// ===========================================================================
= Le fasi <fasi>
// ===========================================================================

Ogni fase si chiude con i test verdi e lascia un editor che funziona; le prime
due non cambiano nulla di ciò che l'utente vede. Ognuna porta la sua parte
della pagina `remote` e del capitolo del manuale, come vuole la lista di
controllo di `documentazione.typ`, e ciò che passa nel manuale esce da questo
progetto.

#ref-table(
  columns: (0.7cm, 5.6cm, 4.6cm, 1fr),
  header: ([], [Che cosa], [Come si prova], [Alla fine]),
  [0], [`Host::Local`; le funzioni senza editor raccolte in `host/`; i nomi remoti nelle funzioni dei nomi; il test che vieta il disco fuori da `host/local.rs`; le corsie per host], [i test di oggi, che non cambiano; test nuovi per i nomi, anche con nomi Windows], [lo stesso editor, con un punto solo per il disco],
  [1], [`wire/`, `agent/`, `rsedit-agent`; `Connection` sopra un programma qualunque], [l'agente nel processo del test, su pipe; un falso `ssh` che esegue lo script con `sh -c` in locale], [un agente che risponde a tutte le operazioni],
  [2], [ssh, lo script, l'installazione, il battito, gli stati, il ponte delle domande; `remote-list`; la feature `embedded-agents`, `build.rs`, `scripts/build-agents.sh`, il job `agents` della CI], [il falso `ssh`; test con un `sshd` vero, saltati se `RSEDIT_SSH_TEST_HOST` non c'è, come la suite delle prestazioni; `rsedit --agents` confrontato con i file in CI], [connettersi a una macchina Linux, vedere le connessioni],
  [3], [i file: aprire, salvare, rileggere, dired, completamento, memoria, sorveglianza], [i test di file e dired ripetuti su un host falso; un falso `ssh` che ritarda, per provare che il thread dei comandi non aspetta], [lavorare sui file di un'altra macchina],
  [4], [i processi, i comandi di shell, eshell; le primitive `host-...`; `manpage` locale], [`eshell_tests` con sh e bash sull'host falso], [una shell remota],
  [5], [lsp, la risalita, l'indice, la ricerca, la compilazione], [`lsp_tests` con il loro server finto sull'host falso], [un server LSP remoto],
  [6], [macOS come macchina remota: l'agente universale nella tabella, la firma, la shell di login (@macos)], [i test con il falso `ssh` anche sul runner macOS della CI, dove l'agente macOS gira davvero], [lavorare su un Mac],
  [7], [Windows come macchina remota: l'avvio e il suo riconoscimento, `remote-host-systems`, il ramo dei nomi di Windows, l'agente Windows (@windows)], [il ramo dei nomi in ogni test dei nomi; i test con il falso `ssh` sul runner Windows], [lavorare su una macchina Windows],
)

Il falso `ssh` è il pezzo che rende tutto provabile senza rete: un programma
di prova che ignora l'host, esegue lo script con `sh -c` e, se glielo si
chiede, ritarda ciò che passa e ne limita la banda. Con lui ogni test della
fase 3 in poi gira anche in CI, e sui runner macOS e Windows prova l'agente di
quel sistema, che la compilazione incrociata da sola non prova.

Dopo, e solo se servirà: un modo senza agente sopra SFTP, per le macchine
senza un agente (FreeBSD, ARM a 32 bit) o su cui non si può eseguire nulla;
`inotify`; altri metodi che portano a una shell POSIX con stdin e stdout puliti
--- `docker exec -i`, `podman`, `sudo`, `wsl` --- che si aggiungono come dati,
una riga di comando per metodo, e usano lo stesso agente; il client su Windows
(@domande).

== Le fasi del taglio allo schermo <fasi-schermo>

Il taglio allo schermo (@schermo) ha fasi sue, indicate con S. Dipendono solo
dalle cornici di `wire/`, che arrivano con la fase 1, e dalle opzioni di ssh di
@aprire; nessuna tocca le primitive o i moduli Lisp.

#ref-table(
  columns: (0.8cm, 5.5cm, 4.6cm, 1fr),
  header: ([], [Che cosa], [Come si prova], [Alla fine]),
  [S1], [la fotografia e gli eventi sul filo: `screen/`, con le differenze per riga e il tema solo quando cambia], [andata e ritorno di ogni tipo; una differenza applicata alla fotografia vecchia dà quella nuova], [nulla di visibile],
  [S2], [il server: `rsedit --server NOME`, il socket, l'ultima fotografia per client, i menu, la fine della sessione], [un client di prova sul socket: un tasto dà una fotografia; due client; un client lento salta stati], [una sessione a cui ci si attacca da un altro terminale della stessa macchina],
  [S3], [il client: `rsedit --attach NOME`, nel terminale e con `--gui`; menu e appunti], [i test della TUI contro un server di prova], [rsedit diviso in due sulla stessa macchina],
  [S4], [attraverso ssh: `--attach HOST:NOME`, il ponte `--attach-stdio`, il server avviato dal ponte], [un falso `ssh`, quello della fase 2 o uno di S4 se viene prima; un `sshd` vero, saltato se `RSEDIT_SSH_TEST_HOST` non c'è], [lavorare su una sessione remota],
  [S5], [le sessioni: elencarle, staccarsi, chiuderle; più client, la dimensione dell'ultimo che scrive], [test sul socket: staccarsi e riattaccarsi ritrova buffer e shell], [riprendere il lavoro dopo una caduta],
  [S6], [il server sull'altra macchina: rsedit cercato nel `PATH`, la copia di sé per lo stesso sistema, la versione del protocollo nel saluto], [il falso `ssh` con un rsedit di un'altra versione], [una macchina nuova al primo collegamento],
)

Le fasi S possono venire dopo la fase 7, come complemento, oppure subito dopo
la fase 1. La seconda strada conviene se le macchine su cui si lavora sono
vicine --- la stessa rete, una VM, WSL, un container ---: il taglio allo
schermo dà da solo quasi tutto, con sei passi invece di otto fasi, e il taglio
al disco arriva dopo per le reti lente.

// ===========================================================================
= Le decisioni <decisioni>
// ===========================================================================

+ *Due tagli, non uno.* Il taglio al disco tiene il testo qui: un tasto non
  aspetta mai la rete, la configurazione è quella locale, e file locali e
  remoti stanno nella stessa sessione. Il taglio allo schermo (@schermo) tiene
  tutto di là: nessuna primitiva cambia, le operazioni pesanti non
  attraversano la rete e la sessione sopravvive al client, ma ogni tasto
  aspetta un giro. Il primo serve sulle reti lente, il secondo su quelle
  vicine e per riprendere il lavoro; condividono ssh, le cornici e le regole
  dei socket. Scartati: sceglierne uno solo, che lascerebbe scoperto l'altro
  caso; e il solo `ssh dev rsedit`, che è già un taglio allo schermo, ma senza
  la finestra grafica e con le sessioni affidate a tmux.
+ *Non un disco montato.* Con sshfs i file remoti sarebbero, per l'editor,
  file locali, e non ci sarebbe niente da scrivere. Ma ogni `stat` e ogni
  lettura sarebbe un giro, un server LSP che indicizza un progetto lo leggerebbe
  tutto attraverso la rete, e la shell e il server girerebbero qui, lontano dal
  progetto. In più sshfs chiede FUSE, che macOS e Windows non hanno da sé.
+ *OpenSSH del sistema, non SSH in Rust.* ssh sa già leggere
  `~/.ssh/config`, parlare con l'agente delle chiavi, attraversare un
  `ProxyJump`, usare una chiave FIDO o Kerberos, e i suoi difetti di sicurezza
  li corregge chi aggiorna il sistema. Scartati: `russh`, che porta un runtime
  asincrono e una pila crittografica, decine di crate da seguire; `ssh2`, che
  porta libssh2 e OpenSSL in C, e un eseguibile che non è più tutto ciò che c'è
  da copiare.
+ *Un agente, non comandi di shell.* Mandare a una shell remota un comando per
  operazione e leggerne l'output, come TRAMP, non chiede di installare nulla,
  ma ogni operazione è un giro e un testo da interpretare, i file binari
  passano in base64, e le regole sono quelle di `find`, `grep` e `stat` di
  quella macchina, che non sono le stesse dappertutto. Scartato anche SFTP da
  solo: non avvia processi, e una risalita o una visita restano un giro per
  directory. SFTP resta il candidato per un modo senza agente, dopo.
+ *Lo stesso codice dall'altra parte.* L'agente chiama `host::local`: la
  scrittura atomica, le esclusioni, la ricerca e i processi sono quelli
  dell'editor. Scartato: un agente scritto a parte, che sarebbe una seconda
  copia della scrittura sicura, delle regole di `.gitignore` e del significato
  dei pattern, e divergerebbe in silenzio.
+ *Un eseguibile piccolo e statico, non l'editor.* Mandare `current_exe()`
  dell'editor costerebbe molte volte di più, con egui dentro, funzionerebbe
  solo verso lo stesso sistema, e collegato alla glibc di oggi non partirebbe su
  una macchina più vecchia. Il costo è un eseguibile in più da costruire per
  ogni sistema che si vuole raggiungere: lo fa un job della CI (@ci).
+ *Gli agenti dentro l'eseguibile.* L'eseguibile resta tutto ciò che c'è da
  copiare, una macchina remota senza internet funziona, e l'agente viene dalla
  stessa compilazione dell'editor. Costa circa 7 MB. Scartato, per ora:
  scaricarli dalla release come fa VS Code dal suo CDN, che chiede internet
  sull'altra macchina; resta la strada se l'eseguibile diventasse troppo
  grande (@peso).
+ *Una feature, e una compilazione che fallisce senza agenti.* Con la sola
  variabile `RSEDIT_AGENTS_DIR` un percorso sbagliato darebbe in silenzio un
  editor senza agenti. La feature dice l'intenzione, e chi la chiede senza
  agenti ha un errore. Spenta, `cargo build` resta quello di oggi. Scartato: un
  `build.rs` che lancia cargo per gli agenti, che ricompila il nucleo in
  un'altra directory e porta la compilazione incrociata dentro ogni build; le
  dipendenze da artefatti, che sarebbero la risposta giusta ma sono instabili.
+ *`rust-lld` per Linux, cargo-zigbuild per macOS e Windows.* Un job solo, su
  Ubuntu, e lo stesso comando in locale. Scartati: compilare gli agenti sui
  runner macOS e Windows, che allunga la CI e non aiuta chi lavora in locale;
  `cross`, che chiede Docker; osxcross, che chiede l'SDK di Apple. La prova
  sull'altro sistema la fanno comunque i suoi runner.
+ *Windows con una connessione in più, la prima volta.* L'agente si copia con
  SFTP e poi è lui il comando di ssh, senza una shell in mezzo. Scartato: uno
  script PowerShell che legge i byte dallo stdin e poi lo passa all'agente:
  PowerShell e .NET hanno i loro buffer, e quanto leggono oltre ciò che si
  chiede non è garantito. Scartato anche un comando che vada bene sia per sh
  sia per cmd, che funzionerebbe per sbaglio.
+ *Una connessione con canali nostri, non un ssh per processo.* Con
  `ControlMaster` ogni processo potrebbe essere un `ssh` a sé che riusa la
  sessione, 11 ms per aprirlo: ma c'è solo su Unix, ogni processo ha un client
  ssh in più, e una risalita resterebbe un comando. I canali del protocollo
  vanno ovunque vada ssh. Il master dell'utente si usa se c'è, ma non si crea.
+ *L'installazione in una connessione sola.* `dd bs=1` costa mezzo secondo per
  1,5 MB, una volta. Scartati: due connessioni, che senza un master chiedono di
  nuovo la password; `head -c`, che non è POSIX e, dove legge con lo stdio,
  come sui BSD, può prendere dalla pipe più di quanto scrive, e portare via
  l'inizio del protocollo.
+ *Un protocollo binario scritto a mano.* Interi e lunghezze, due centinaia di
  righe. Scartati: JSON, che l'interprete ha già, ma che chiede base64 per i
  byte di un file, un terzo in più, e il tempo di leggerlo; `serde` e un formato
  binario, che sono crate.
+ *Finestre per canale e per il grosso.* ssh ha un controllo di flusso, ma per
  canale di ssh, e qui il canale è uno: senza finestre nostre un programma
  remoto che stampa più di quanto un modo legge riempirebbe la memoria
  dell'editor, o fermerebbe tutti gli altri canali. Scartato: affidarsi alla
  finestra di ssh, che mette megabyte davanti a una risposta piccola.
+ *Il nome alla TRAMP.* `/ssh:HOST:/percorso` è un nome di file come gli altri:
  si scrive in `C-x C-f`, si completa, si salva nella storia e tra i file
  recenti, e ogni primitiva lo accetta senza argomenti nuovi. Scartati: un URI
  `ssh://HOST/percorso`, che nessuno scrive in un prompt di file; un tipo
  nuovo per i nomi, che cambierebbe ogni firma che oggi prende una stringa.
+ *La directory decide dove gira un processo.* Come `start-file-process` di
  Emacs, ma per ogni processo: dired, compile, eshell e lsp funzionano senza
  saperlo. Il caso opposto, un processo che deve restare locale, ha già il suo
  strumento, `with-directory`. Scartato: un argomento `:host` per ogni
  primitiva, che chiederebbe di cambiare ogni modulo che avvia un processo.
+ *Un nome assoluto scritto è assoluto, uno ricevuto è dell'host.* Chi scrive
  `/etc/hosts` in un prompt vuole quel file, come in Emacs; chi legge
  `/home/leo/a.rs:10:5` nell'output di un compilatore remoto vuole il file di
  quella macchina. Scartato: una regola sola, che sbaglierebbe sempre in uno
  dei due casi.
+ *La memoria breve per ciò che è sincrono.* Il completamento elenca una
  directory a ogni tasto, dired chiede di ogni nome se è una directory. Senza
  memoria ogni tasto è un giro; con una memoria lunga un file creato da una
  shell non si vedrebbe. Due secondi, e l'editor dimentica da sé ciò che
  cambia lui stesso. Scartato: rendere asincrone tutte le primitive, che
  cambierebbe ogni modulo.
+ *Il thread dei comandi non apre connessioni.* Un'apertura può chiedere una
  password, e la password si chiede su quel thread. Scartato: aspettare con una
  scadenza, che ferma l'editor per tutta la scadenza ogni volta che una
  password serve.
+ *Le copie di recupero restano locali.* Servono proprio quando la rete non
  c'è, e non costano un giro ogni trenta secondi.
+ *La sorveglianza la fa l'agente.* Il watcher chiederebbe ogni tre secondi una
  `stat` per buffer; l'agente la fa sul suo disco e scrive solo quando qualcosa
  cambia.
+ *askpass, non un terminale.* Uno pseudoterminale per ssh chiederebbe
  `openpty` o ConPTY, e di leggere le domande in un flusso pieno di sequenze
  del terminale. `SSH_ASKPASS` dà una domanda per volta, come argomento.
  Scartato anche `BatchMode` e basta: chi usa una password non potrebbe
  connettersi.
+ *Nel nucleo, non in un plugin nativo.* `todo.org` pensava a un plugin
  nativo. Ma il remoto cambia il significato delle primitive del nucleo ---
  dove si legge un file, dove parte un processo --- e un plugin, oggi una
  cartella di moduli Lisp, non può intercettarle; un plugin in Rust caricato a
  run time chiederebbe un'interfaccia binaria stabile che Rust non ha.
  L'interprete non deve cambiare: `risp` non sa nulla di questo progetto. La
  parte che si può sostituire --- i comandi, l'elenco, gli host della
  configurazione --- sta in `remote.lisp`.
+ *`setenv` non attraversa.* È l'ambiente dell'editor; quello di un processo
  remoto è il login di quella macchina, più `:environment`. Scartato: copiare
  le variabili cambiate, che porterebbe `PATH` e `HOME` locali dove sono
  sbagliati.
+ *Le sessioni che sopravvivono sono del taglio allo schermo.* Un agente che
  restasse vivo dopo la caduta dovrebbe ritrovare canali, processi e richieste
  a metà, e il client un editor che non sa che cosa sia successo nel frattempo.
  Il server di @schermo tiene l'editor intero, e riattaccarsi è il suo modo
  normale di lavorare. L'agente resta senza stato: finisce con la connessione.
+ *Il server è un front-end.* `rsedit --server` usa solo la superficie
  pubblica di `rsedit_core`, come la TUI e la finestra: il nucleo non sa di
  essere remoto, e nessuna sua parte cambia. Scartato: un server dentro il
  nucleo, che gli darebbe un protocollo e un socket che nessun altro usa.
+ *Fotografie strutturate, non i byte di un terminale.* Mandare l'output della
  TUI è ciò che `ssh dev rsedit` fa già; la fotografia porta anche i menu, le
  facce e gli appunti, e la finestra grafica la sa disegnare. Scartato: il
  flusso del terminale, che solo un terminale sa leggere.
+ *Sempre l'ultima fotografia.* Al più una in volo per client: se il client è
  indietro, il server manda lo stato di adesso e non quelli intermedi. Su una
  rete lenta lo schermo salta degli stati ma non accumula ritardo, e gli
  eventi del client non si perdono mai. Scartato: una coda di fotografie, che
  su una rete lenta mostra un passato sempre più lontano.
+ *Un socket Unix, non una porta.* Come tmux: lo apre solo l'utente, in una
  directory `0700`, e da un'altra macchina ci si arriva con ssh, che ha già
  autenticato. Scartato: una porta TCP con un gettone, come il server di VS
  Code, che è una superficie in più da difendere.
+ *Niente eco predetta.* mosh mostra subito il carattere scritto e lo
  corregge dopo. Qui ogni tasto è un comando Lisp --- vim in Normal,
  electric-pair, overwrite --- e una predizione sbagliata sarebbe frequente.
  Sulle reti lente c'è il taglio al disco.
+ *Una dimensione per sessione.* La fotografia ha la dimensione del client che
  ha scritto per ultimo; gli altri la disegnano tagliata o con un margine.
  Scartato: la dimensione del client più piccolo, che stringe tutti gli altri.
+ *rsedit installato sull'altra macchina.* L'editor intero pesa 5,7--11,4 MB
  per piattaforma: non si porta dentro l'eseguibile come gli agenti. Il client
  copia se stesso quando il sistema è lo stesso, e altrimenti dice che cosa
  installare. Scartato: incorporare l'editor per ogni sistema.

// ===========================================================================
= Domande aperte <domande>
// ===========================================================================

- *Il client su Windows.* OpenSSH c'è, `ControlMaster` no, e il progetto non
  ne ha bisogno. Da provare: che `SSH_ASKPASS` e `SSH_ASKPASS_REQUIRE` valgano
  in Win32-OpenSSH come sopra. Il ponte non ha socket Unix nella libreria
  standard su Windows: un socket TCP su `127.0.0.1` con un gettone casuale
  nell'ambiente dell'helper, preso dalla casualità del sistema.
- *Il Mac.* Che il sistema accetti la firma ad hoc che Zig mette, e che un
  agente scritto da `dd` non sia in quarantena: si prova sul runner macOS.
- *Windows remoto.* Che un eseguibile rinominato mentre gira possa avviare il
  nuovo passandogli gli handle del canale; quale shell risponda con
  `DefaultShell` impostato a PowerShell, e come si scrive lì il comando; un
  agente per Windows su ARM.
- *Le versioni di Zig.* cargo-zigbuild segue Zig da vicino: quale coppia
  fissare, e ogni quanto aggiornarla.
- *I nomi che non sono UTF-8* sull'altra macchina: il protocollo li porta come
  byte, ma un nome dell'editor è una stringa UTF-8. Come mostrarli, e come
  aprirli, va deciso, e conviene deciderlo insieme per i file locali.
- *I testi delle domande di ssh.* Riconoscere la domanda sulla chiave di un
  host dal testo è provato con OpenSSH 9.6; i testi delle altre versioni vanno
  raccolti nei test del ponte, uno per versione.
- *Una home in cui non si può eseguire* (`noexec`): serve un'impostazione per
  host che dica dove installare l'agente.
- *I file molto grandi*, già nella lista dell'autore: un `Read` con limite
  c'è; che cosa fare oltre il limite è una domanda dei file grandi, non del
  remoto.
- *Un `.bashrc` lento* allunga ogni connessione e la lettura dell'ambiente di
  login: quanto aspettare prima di arrendersi, e se dirlo all'utente.
- *Quale taglio per primo.* Dipende dal ritardo delle macchine su cui si
  lavora davvero: va misurato l'eco di un tasto nel taglio allo schermo su una
  rete locale, sul Wi-Fi di casa e su una rete mobile, prima di decidere
  l'ordine delle fasi (@fasi-schermo).
- *La password nella finestra.* Il client grafico non ha un terminale su cui
  ssh possa chiedere, né un minibuffer: chiavi e agente delle chiavi,
  l'askpass del sistema, o una finestra di dialogo del client.
- *La configurazione locale in una sessione remota.* Portare il proprio
  `init.lisp` sul server all'avvio della sessione, e che cosa fare quando la
  macchina remota ne ha uno suo.
- *Le sessioni su una macchina Windows*, che non ha socket Unix nella libreria
  standard: un socket TCP su `127.0.0.1` con un gettone, come per il ponte
  delle password.
- *Due client di dimensioni diverse.* La regola dell'ultimo che scrive è
  semplice; va vista nell'uso, per esempio con il portatile e il fisso
  attaccati insieme.
