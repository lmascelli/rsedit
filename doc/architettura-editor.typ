#import "style.typ": *

#show: preamble.with(
  title: "L'editor di rsedit",
  subtitle: [Architettura della libreria `rsedit_core` e dei suoi due front-end --- manuale per lo sviluppatore],
)

#set text(lang: "it")

// Le figure disegnano il codice in linea piccolo, così una casella può
// nominare un tipo e restare leggibile.
#let canvas = canvas.with(code-size: 7.4pt)
// Nelle celle strette il testo giustificato apre spazi enormi tra le parole.
#show table: set par(justify: false)

// Un estratto di codice: l'etichetta dice da dove viene. Gli estratti sono
// semplificati (commenti tolti, generici abbreviati), mai inventati: ogni riga
// corrisponde a una riga del sorgente indicato.
#let estratto(origine, corpo) = block(breakable: false, above: 0.9em, below: 0.9em)[
  #text(size: 8pt, fill: dim)[da #raw(origine) --- estratto semplificato]
  #v(-0.45em)
  #code-block-size.update(7.8pt)
  #corpo
  #code-block-size.update(9pt)
]

// Un rimando a una scheda del rapporto sui problemi (rapporto-problemi.typ).
#let rapporto(id) = text(size: 0.85em, fill: warm)[(→ #id)]

#outline(depth: 2, indent: auto)

// ===========================================================================
= Introduzione
// ===========================================================================

Questo manuale descrive la libreria `rsedit_core` (`core/src/`), i moduli Lisp
che ne fanno l'editor (`core/lisp/`) e i due front-end che la usano (`src/`):
il terminale e una finestra grafica. Il linguaggio è descritto a parte, nel
manuale dell'interprete del repository `risp`: qui l'interprete è dato per
noto, e si spiega come l'editor lo ospita, come trasforma un tasto in un
comando, come conserva il testo, come lavora in background e come descrive lo
schermo a chi lo disegna. Le regole con cui è scritta tutta la documentazione
di rsedit, questo manuale compreso, sono in `documentazione.typ`.

La libreria è un editor #emph[senza testa]. Non apre un terminale, non legge la
tastiera e non disegna: riceve eventi già tradotti nel proprio vocabolario
(`KeyEvent`, `MouseEvent`, testo incollato, dimensioni) e restituisce, quando le
viene chiesto, una fotografia immutabile di ciò che andrebbe mostrato
(`FrameSnapshot`). Tutto ciò che sta in mezzo --- buffer, finestre, modi,
comandi, lavori di sfondo --- è in `rsedit_core`, e quasi tutto il
comportamento visibile all'utente è scritto in Lisp nei moduli di `core/lisp/`.

#key[
  Due confini reggono l'architettura. L'interprete è un crate a sé, `risp`, e
  non può nominare alcun tipo dell'editor: questo permette di provarlo e
  riusarlo da solo. E `ui/` non nomina nulla di `editor/`, come verificano i
  test (`tests::layering_tests`): questo permette di scrivere un renderer contro
  una fotografia invece che contro gli interni della libreria.
]

== Come leggere questo manuale

Il @panoramica-editor e il @ciclo-vita danno il quadro: gli strati, i thread,
che cosa succede dall'avvio al ciclo degli eventi. Poi il manuale segue il
percorso di un tasto: lo stato che attraversa (@stato), la risoluzione e
l'esecuzione del comando (@tasto, @comandi, @minibuffer), il testo che il
comando modifica (@buffer, @testo), i modi che lo interpretano (@modi), il
lavoro che continua in background (@sfondo) e la fotografia che il front-end
disegna (@frame). Gli ultimi capitoli sono di riferimento: le macro (@macro),
le primitive dell'editor (@primitive), i moduli Lisp (@moduli-lisp), i test
(@test) e le ricette per i cambiamenti più comuni (@ricette). Ogni capitolo
finisce con le sue decisioni: il problema, la scelta, che cosa comporta e
l'alternativa scartata.

Gli estratti di codice sono presi dal sorgente e semplificati: commenti tolti,
parametri generici abbreviati, rami ripetitivi riassunti. Ogni riga di un
estratto corrisponde a una riga del file indicato sopra di esso; il percorso è
relativo a `core/src/`. I file sorgente rimandano al manuale con
``Design: `doc/architettura-editor.typ, <etichetta>`.``, e le etichette dei
capitoli e delle sezioni non cambiano, perché il codice le nomina.

Ogni affermazione è stata letta nel codice; i comportamenti che dipendono
dall'esecuzione (avvio, undo, comandi di shell, colorazione) sono stati
osservati con piccoli programmi che usano la libreria come farebbe un
front-end.

== Comportamento e difetti

Questo manuale descrive il comportamento #emph[attuale] del codice, anche dove
quel comportamento è un difetto. I difetti sono descritti, con la riproduzione
e una correzione proposta, nel #emph[Rapporto sui problemi del codice]
(`rapporto-problemi.typ`). Dove il manuale descrive un punto che il rapporto
considera un difetto, un rimando scritto `#rapporto("ID")` indica la scheda
corrispondente; quando il difetto viene corretto si aggiorna la descrizione
qui, si toglie il rimando, e la scheda passa tra le risolte.

== Convenzioni

- I nomi in `monospazio` sono identificatori: tipi e funzioni Rust
  (`run_command_form`), primitive e variabili Lisp (`call-interactively`,
  `mouse-mode`), file (`editor/keys.rs`, relativo a `core/src/` salvo
  indicazione diversa).
- Nei diagrammi le caselle grigie sono dati o stato, quelle bianche funzioni o
  passi, quelle azzurre appartengono a un altro thread o al front-end, quelle
  rosate sono errori. Nei diagrammi di sequenza le frecce continue sono
  chiamate e quelle tratteggiate risposte.
- «Primitiva» è una funzione Rust registrata nell'ambiente Lisp; «comando» è
  una funzione (Rust o Lisp) registrata anche nel registro dei comandi, e quindi
  raggiungibile con `M-x` e capace di farsi chiedere gli argomenti.

// ===========================================================================
= Panoramica <panoramica-editor>
// ===========================================================================

== Gli strati

`lib.rs` elenca i moduli in ordine di dipendenza: ognuno usa quelli sopra di sé
e, di quelli sotto, solo ciò che la sua voce dichiara. La figura li mostra dal
basso verso l'alto, cioè nella direzione in cui si costruisce.

#canvas(height: 11.4cm)[
  #node(8.1cm, 0.4cm, 15.8cm, 0.7cm, [`src/` --- i front-end, il terminale (crossterm) e la finestra (egui): traducono gli eventi, disegnano la fotografia], fill: accent.lighten(85%))
  #group(0.1cm, 1.2cm, 16.0cm, 2.2cm, [uno strato: si usano a vicenda])
  #node(4.0cm, 1.9cm, 7.6cm, 0.7cm, [`editor/` --- `EditorState`, la facciata], fill: paper)
  #node(12.15cm, 1.9cm, 7.7cm, 0.7cm, [`primitives/` --- ciò che Lisp può chiamare])
  #node(2.77cm, 2.85cm, 5.13cm, 0.7cm, [`modes/` --- modi e lessici])
  #node(8.1cm, 2.85cm, 5.13cm, 0.7cm, [`jobs/` --- i lavori dell'editor])
  #node(13.43cm, 2.85cm, 5.13cm, 0.7cm, [`feature/` --- minibuffer, isearch])
  #node(8.1cm, 3.95cm, 15.8cm, 0.7cm, [`managers/` --- lo stato, in compartimenti, ognuno sotto un lock], fill: paper)
  #node(8.1cm, 4.95cm, 15.8cm, 0.7cm, [`screen/` --- la fotografia e gli eventi sul filo, per un front-end in un altro processo])
  #node(8.1cm, 5.95cm, 15.8cm, 0.7cm, [`ui/` --- la descrizione dello schermo: finestre, layout, facce, `FrameSnapshot`. Non disegna nulla])
  #node(4.0cm, 7.95cm, 7.6cm, 2.7cm, [`input.rs`, `commands.rs` --- tasti, keymap, comandi])
  #node(12.15cm, 6.95cm, 7.7cm, 0.7cm, [`agent/` --- l'agente, con `host/` e `wire/`])
  #node(12.15cm, 7.95cm, 7.7cm, 0.7cm, [`host/` --- la macchina di un file, il suo disco])
  #node(12.15cm, 8.95cm, 7.7cm, 0.7cm, [`text/` --- ricerca, rettangoli, kill ring])
  #node(4.0cm, 9.95cm, 7.6cm, 0.7cm, [`paths.rs` --- le directory dell'editor])
  #node(12.15cm, 9.95cm, 7.7cm, 0.7cm, [`buffer/` --- testo, undo, cache], fill: paper)
  #node(5.4cm, 10.9cm, 10.4cm, 0.6cm, [`work/` --- il lavoro in background: WorkManager, esecutore, thread], fill: paper)
  #node(13.45cm, 10.9cm, 5.1cm, 0.6cm, [`wire/` --- cornici e campi], fill: paper)
]

Fino a `managers/` le frecce sono omesse perché la regola è una sola: ogni
livello può usare tutti quelli disegnati sotto di lui. `work/` non conosce
l'editor: un buffer emette un suo argomento senza sapere chi lo ascolta
(@argomenti). Nemmeno `host/` lo conosce: fa ciò che si chiede a una
macchina, e quale macchina lo dice l'editor (@smistamento). Né `wire/`, che
l'agente usa così com'è, né `screen/`, che scrive la fotografia con i suoi
campi (@remoto-protocollo), né `agent/`, che risponde con `host/` e `wire/`
soltanto (@remoto-agente). I cinque moduli in alto sono uno strato solo, non un ordine:
si usano a vicenda --- `editor/` installa le primitive e avvia i lavori, che
agiscono sull'editor --- e la mappa li elenca per ciò che sono.
L'interprete non è nella figura: è il crate `risp`, che non conosce l'editor;
le sue espressioni compaiono da `input.rs` in su.

La regola ha quattro eccezioni, dichiarate. `buffer/` conserva alcuni tipi che
vengono da più in alto, le facce di `ui/` (negli overlay e nel testo virtuale)
e gli stati della colorazione e della scansione di `modes/` (nelle due cache
del testo, @cache-testo). `input.rs` lega i tasti a espressioni Lisp,
`ELispExp`, il cui tipo nomina `EditorState` di `editor/` (@keymap). `ui/`
compone le finestre sulla tabella dei buffer, `Buffers` di `managers/`, e
usa `ELispExp` per dare a Lisp l'id di una finestra e per leggere lo stato che
un modo mette nella riga di stato. E
`managers/` conserva i modi maggiori e le tabelle sintattiche di `modes/`, e le
espressioni Lisp che i comandi, i legami e gli hook registrano
(@compartimenti); le finestre, le facce e il tema che conserva vengono da
`ui/`, che gli sta sotto. Per ogni modulo da `wire/` a `managers/`,
`layering_tests` tiene l'elenco di ciò che usa da più in alto: vuoto, tranne
per questi quattro. Un uso nuovo fa fallire il test finché non lo si aggiunge
lì e nella mappa di `lib.rs`.

== Dove sta cosa

#ref-table(
  columns: (3.4cm, 1fr),
  header: ([Percorso], [Contenuto]),
  [`lib.rs`], [Ordine dei moduli e superficie pubblica (`pub use`). Tutto il resto è `pub(crate)`.],
  [`paths.rs`], [Le directory dell'editor, configurazione, dati, cache e stato, secondo le convenzioni di ogni sistema: `app_dir` (@directory); quella in cui l'editor scrive i propri dati, `shipped_data_dir`; e i nomi dei file, resi assoluti e smontati senza chiedere al disco (@nomi-file).],
  [`shipped_data.rs`], [I moduli, i temi e le pagine che l'eseguibile porta con sé, e la loro scrittura nella directory dei dati: `ensure_in`, `restore_data` (@dati-distribuiti).],
  [`buffer/`], [`Buffer`, `BufferTrait`, `GapBuffer`, undo, mark, overlay, fold, testo virtuale, cache di colorazione (`syntax.rs`) e di scansione (`scan.rs`), timbro del file su disco (`disk.rs`), codifica del file (`coding.rs`, @codifiche).],
  [`text/`], [Ciò che si può calcolare sul testo conoscendo solo `BufferTrait`: la ricerca (`search.rs`), le sessioni di ricerca incrementale e di sostituzione (`isearch.rs`, `replace.rs`), il kill ring, i rettangoli, le liste di posizioni (`results.rs`), il riempimento (`fill.rs`).],
  [`host/`], [La macchina su cui sta un file, `Host`, e le sue operazioni (`mod.rs`); il disco di questa macchina per i file dell'utente (`local.rs`), con la visita dell'indice e il testo dei file da cercare, e l'avvio dei suoi processi, `spawn`; ciò che si fa a un processo avviato, `Process` (`process.rs`, @processi-figli); un pty e il programma che vi gira (`pty.rs`, con `pty/unix.rs` e `pty/windows.rs`, @term-pty); la sintassi dei file di esclusione (`ignore.rs`) (@smistamento); un'altra macchina attraverso il suo agente, in `remote/`: la connessione, i suoi thread e le richieste in volo (`connection.rs`), i canali dei processi (`channel.rs`) (@remoto-connessione), la memoria breve delle sue risposte (`cache.rs`, @remoto-file).],
  [`agent/`], [L'agente: `serve_agent` e lo smistamento delle cornici (`mod.rs`), il saluto (`hello.rs`), le operazioni sul disco e i loro quattro thread (`ops.rs`), i processi, i loro thread e le finestre dei loro canali (`processes.rs`), l'ambiente di login e `print_env` (`environment.rs`), la sorveglianza dei file (`watch.rs`), le tre code e lo scrittore (`writer.rs`) (@remoto-agente).],
  [`input.rs`], [`KeyEvent`, `KeyCode`, `MouseEvent`, `Keymap`, `TransientKeymap`, la lettura e la scrittura dei nomi dei tasti (`parse_key_sequence`, `describe_keys`), i legami scritti in Rust (`fill_default_keymaps`).],
  [`commands.rs`], [`ArgSpec`, `PrefixArg`, `Invocation`, `PendingCommand`, `CommandRegistry`: il vocabolario dei comandi.],
  [`managers/`], [I compartimenti dello stato: `Buffers`, `Windows`, `Tabs`, `Modes`, `Commands`, `KillYank`, `Macros`, `History`, `Visits`, `KeptValues`, `Findings`, `Log`, `Runtime`, `Loader`.],
  [`editor/`], [`EditorState` e le porte dei compartimenti (`mod.rs`); la metà della facciata di ogni compartimento, nel file con il suo nome (`buffers.rs`, `windows.rs`, `tabs.rs`, `modes.rs`, `commands.rs`, `kill_yank.rs`, `macros.rs`, `log.rs`, `runtime.rs`, `loader.rs`, `visits.rs`, `findings.rs`); ciò che coordina più cose, nei file che portano il nome di ciò che coordinano (`keys.rs`, `mouse.rs`, `frame.rs`, `boot.rs`, `settings.rs`, `replace.rs`, `results.rs`, `background.rs`, `session.rs`, `work.rs`). Vedi @coppie.],
  [`primitives/`], [Le 331 primitive dell'editor, in 44 moduli, e `install_primitives`.],
  [`modes/`], [`MajorMode` (`mod.rs`), la grammatica di colorazione (`grammar.rs`), la tabella sintattica (`syntax_table.rs`) e lo scanner delle espressioni, che la legge (`sexp.rs`) (@modi).],
  [`jobs/`], [I lavori di sfondo dell'editor: `Highlighter`, `Prescanner`, `FileWatcher` e `AutoSaver` (@lavori-editor).],
  [`feature/`], [Le due funzionalità che non possono dipendere da un file Lisp: il minibuffer e la ricerca incrementale (@minibuffer).],
  [`wire/`], [Le cornici (`frame.rs`) e i campi scritti a mano, `Writer` e `Reader` (`fields.rs`); i tipi, le operazioni, il saluto e `Install` dell'agente, lo stato di un percorso, `Status` (`agent.rs`) (@remoto-protocollo).],
  [`work/`], [Il WorkManager: il nucleo dello scheduler, l'esecutore, il registro, i thread dedicati, il watchdog, gli argomenti e le opzioni (@sfondo).],
  [`ui/`], [La descrizione dello schermo: l'albero delle finestre e le flottanti (`windows.rs`), il numero di una tab, `TabId`, e la barra delle tab (`tab_bar.rs`, @le-tab), la composizione di una finestra (`compose.rs`), le righe e le loro colonne (`layout.rs`), il margine dei numeri (`gutter.rs`), le segnalazioni sullo schermo (`findings.rs`), la riga di stato (`mode_line.rs`), facce e temi (`faces.rs`), `FrameSnapshot` (`frame.rs`), ciò che un front-end sa disegnare, `Capabilities` (`front_end.rs`, @capacita), quante celle del frame prende il testo di un buffer in scala (`text_scale.rs`, @zoom) (@frame).],
  [`screen/`], [La fotografia sul filo, intera o per righe, con il tema solo quando cambia (`snapshot.rs`); gli eventi del front-end, `Input` (`events.rs`); i tipi dei messaggi e il saluto dello schermo (`mod.rs`) (@remoto-protocollo).],
  [`tests/`], [Circa cento file di test dell'editor, più `perf/` (@test).],
  [`../lisp/`], [I moduli Lisp distribuiti con l'editor, in tre cartelle: `base/`, `features/`, `languages/` (@moduli-lisp).],
  [`../build.rs`], [Scrive in `OUT_DIR/shipped_data.rs` la tabella dei moduli, dei temi e delle pagine del manuale, presi con `include_bytes!`, e il timbro che dice quali dati sono (@dati-distribuiti).],
  [`../../src/`], [I front-end: `main.rs` (la riga di comando e l'avvio); `front_end.rs`, il trait `FrontEnd`, ciò che l'editor sa di un front-end e il suo avvio (@front-end); `tui/`, il terminale, con il ciclo in `mod.rs`, i tasti e il mouse in `input.rs`, i colori in `colour.rs` e il disegno in `render.rs` (@ciclo-tui, @tui); `gui/`, una finestra grafica con egui, con `Core` in `mod.rs`, il ciclo in `app.rs`, i tasti in `keys.rs` e il disegno in `paint.rs` (@gui).],
  [`../../agent/`], [Il crate `rsedit-agent`, con `rsedit_core` come sola dipendenza: `main.rs`, che con `--print-env` chiama `print_env` e altrimenti `serve_agent` sul suo stdin e sul suo stdout; `tests/`, che avvia l'eseguibile (@remoto-agente).],
  [`../../build.rs`], [Con la feature `embedded-agents`, scrive in `OUT_DIR/agents.rs` la tabella degli agenti presi da `target/agents` con `include_bytes!` (@remoto-distribuzione).],
  [`../../scripts/`], [`build-agents.sh`, che compila gli agenti per ogni sistema in `target/agents` con `SHA256SUMS`, e `agents-requirements.txt`, le versioni fissate di cargo-zigbuild e Zig (@remoto-distribuzione).],
)

== La superficie pubblica

Un front-end vede soltanto ciò che `lib.rs` riesporta: `EditorState`,
`create_global_env`, `BufferTrait`, `GapBuffer`, i tipi di input (`KeyEvent`,
`KeyCode`, `KeyModifiers`, `MouseEvent`, `MouseKind`, `MouseButton`), i tipi
della fotografia (`FrameSnapshot`, `RenderableWindowView`, `Highlight`,
`GutterCell`, `Separator`, `Rect`, `Face`, `Style`, `Color`, `Theme`,
`NAMED_COLORS`), ciò che un front-end sa disegnare (`Capabilities`,
@capacita), dall'interprete `Env`, `LispContext`, `Parser` ed `eval`, i
compartimenti `Buffers` e `Windows`, le directory dell'editor (`app_dir`,
`AppDir`, `DirOptions`, `DirError` e i nomi delle variabili `CONFIG_DIR`,
`CACHE_DIR`, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME`, @directory), più
`mouse_mode`, `MOUSE_MODE`, `isolate_config_for_tests` e l'alias
`ELispExp<B>` (`LispExp<EditorState<B>>`). A parte, per l'eseguibile
dell'agente, `serve_agent` (@remoto-agente). I metodi di `EditorState` che un
front-end usa sono pochi:

#ref-table(
  columns: (5.2cm, 1fr),
  header: ([Metodo], [Uso]),
  [`create_global_env::<B>()`], [Costruisce editor e ambiente Lisp, carica la configurazione.],
  [`handle_key_event(ev, &env)`], [Un tasto premuto.],
  [`handle_paste(text, &env)`], [Un incolla «bracketed», come un solo comando.],
  [`handle_mouse_event(ev, &env)`], [Un evento del mouse; risponde se ha cambiato qualcosa.],
  [`set_capabilities(c)`], [Ciò che il front-end sa disegnare, prima della prima fotografia (@capacita).],
  [`resize(env, w, h)`], [Nuove dimensioni del terminale o della finestra, in celle.],
  [`snapshot(&env, w, h)`], [La fotografia da disegnare.],
  [`next_redraw_in(&env, &frame)`, `drag_scroll_in()`], [Quanto si può aspettare prima di ridisegnare anche senza eventi.],
  [`tick(&env)`], [Il tempo è scaduto: esegue ciò che era in attesa (callback di sfondo, scorrimento durante il trascinamento).],
  [`on_background_change(sveglia)`], [Una funzione che il lavoro di sfondo chiama quando ha cambiato lo schermo: sveglia il ciclo del front-end (@utenti-sfondo).],
  [`is_running()`], [Falso dopo `quit`.],
  [`exit(&env, entro)`], [All'uscita normale: esegue `kill-editor-hook`, poi `shutdown` (@uscire).],
  [`shutdown(entro)`], [All'uscita, da `exit` o da sola per un panic: ferma il lavoro di sfondo e scrive nel file le ultime righe del log.],
  [`start_log_file`, `enable_log_file`, `log_diagnostic`, `set_echo_message`, `take_backtrace_suffix`], [Diagnostica.],
)

== I thread

L'editor usa più thread, ma uno solo esegue i comandi: il principale, su cui
gira il ciclo del front-end, quello del terminale o quello di eframe per la
finestra. La figura mostra chi esiste. Gli altri thread dell'editor
appartengono al WorkManager (@sfondo), e portano il suo numero nel nome; la TUI
ha in più un thread suo, che legge il terminale e manda gli eventi nel canale
del ciclo (@ciclo-tui).

#canvas(height: 7.6cm)[
  #group(0.1cm, 0.3cm, 7.6cm, 5.6cm, [thread principale (comandi)])
  #node(3.9cm, 1.2cm, 6.8cm, 0.8cm, [ciclo del front-end (TUI o finestra)], fill: accent.lighten(85%))
  #node(3.9cm, 2.4cm, 6.8cm, 0.8cm, [`handle_key_event` → `run_command_form`])
  #node(3.9cm, 3.6cm, 6.8cm, 0.8cm, [hook, callback dovute (`tick`), `snapshot`])
  #node(3.9cm, 4.9cm, 6.8cm, 1.0cm, [l'unico thread che apre prompt\ e su cui girano i comandi], fill: paper)

  #group(8.5cm, 0.3cm, 7.6cm, 2.0cm, [esecutore (`w1 executor`)])
  #node(12.3cm, 0.95cm, 6.8cm, 0.6cm, [`highlighter`, `prescanner` (classe alta)])
  #node(12.3cm, 1.75cm, 6.8cm, 0.6cm, [`file-watcher`, `auto-saver`, lavori Lisp])

  #group(8.5cm, 2.7cm, 7.6cm, 1.3cm, [watchdog (`w1 watchdog`)])
  #node(12.3cm, 3.35cm, 6.8cm, 0.6cm, [passi bloccati, thread finiti, file di log])

  #group(8.5cm, 4.4cm, 7.6cm, 1.5cm, [un thread dedicato per lavoro che si blocca])
  #node(12.3cm, 5.1cm, 6.8cm, 0.6cm, [comandi di shell, processi dialoganti, ricerche, risalite])
  #carrow((7.3cm, 2.4cm), (8.9cm, 1.4cm), colour: accent)

  #group(0.1cm, 6.2cm, 7.6cm, 1.2cm, [lettore del terminale (`terminal input`)])
  #node(3.9cm, 6.85cm, 6.8cm, 0.6cm, [`read()` di crossterm → canale del ciclo], fill: accent.lighten(85%))
]

La freccia è la casella con cui il thread dei comandi consegna il lavoro
all'esecutore. Tutti condividono lo stesso `EditorState` (clonato: ogni campo è
un `Arc`) e, i lavori che lo usano, lo stesso ambiente Lisp. Il carburante, il
permesso di `yield`, il contrassegno del comando per l'undo, i dati di
`string-match` e il segno di `in_worker` sono invece per thread (variabili
`thread_local!`). I lavori di sfondo non chiamano mai Lisp sul proprio thread
quando l'effetto deve toccare l'interfaccia: lasciano una #emph[callback
dovuta], che il thread principale esegue tra un comando e l'altro
(@utenti-sfondo). Fuori dal WorkManager restano i thread di `(spawn ...)`, che
l'interprete avvia da sé, e il breve `stop process` di un processo fermato,
che un'uscita non aspetta: a quel punto è `shutdown` a uccidere ciò che resta
dei processi (@processi-figli). Un processo dialogante ha tre thread, ma il
WorkManager ne conosce uno: gli altri due vivono dentro il suo
(@processi-dialoganti).

// ===========================================================================
= Il ciclo di vita del programma <ciclo-vita>
// ===========================================================================

== Dal `main` al ciclo degli eventi

`src/main.rs` legge la riga di comando --- i file da aprire, `--gui`,
`--font FILE`, `--help`, `--restore-data`, che riscrive i dati dell'editor
ed esce senza costruirne uno (@dati-distribuiti), `--sessions`, che elenca le
sessioni vive ed esce anche lei senza editor, e `--server NOME`, per cui lega
il socket della sessione prima di costruirlo (@remoto-schermo) --- e chiama
`create_global_env::<GapBuffer>()`; poi
attiva il file di log `rsedit.log` nella directory della cache (@directory)
con `start_log_file`, legge la sessione lasciata dall'avvio precedente con
`load_session` (@memoria), e chiama `finish_startup` (`editor/boot.rs`):
esegue `after-init-hook`, apre i file della riga di comando uno dopo l'altro
con `startup--open-files`, che chiama `find-file-async` e passa al file dopo
nella sua risposta, o subito se la richiesta è rifiutata, ed esegue
`editor-startup-hook` dopo l'ultimo (@hook). Poi entra
nel ciclo di un front-end: con `--server`, scelto prima di guardare lo
standard input, `Listening::run`, il server delle sessioni, senza terminale né
finestra; altrimenti `tui_main`, il terminale, se lo standard input è un
terminale e `--gui` non è chiesto, e `gui_main`, una finestra grafica, se no.
`--server` e `--sessions` ci sono solo su Unix: su Windows `main` risponde
che le sessioni non ci sono. Il nome di una sessione lo controlla
`session_name` mentre legge la riga: lettere, cifre, `-`, `_` e `.`, al più
32, né `.` né `..`. Un errore di avvio dell'interprete viene stampato e il programma
esce; un errore nell'apertura dei file finisce nell'area dei messaggi. All'uscita
`ShutDownOnExit` scrive la sessione con `save_session`, se non si sta
srotolando un panic, e chiama `shutdown`, anche per un panic, che ferma il
lavoro di sfondo e scrive nel file le ultime righe del log.

Il file di log è di un editor solo. `enable_log_file` lo apre senza
troncarlo, ne prende il blocco del sistema operativo (`File::try_lock`) e
solo allora lo svuota, e lo scrive in coda: un secondo editor aperto insieme,
trovandolo bloccato, scrive in `rsedit-PID.log` accanto, e lo dice nel log.
Prima il secondo troncava il file del primo, che continuava a scrivere dalla
posizione a cui era arrivato, sopra le righe dell'altro. Il blocco se ne va
con il processo, anche dopo un crash, e l'editor che parte dopo riprende
`rsedit.log`; dove il filesystem non ha blocchi, il file si usa come prima.
Quando non c'è una directory della cache, o il file non si può creare,
`start_log_file` lo dice nel log e nell'area messaggi, se lì non c'è già
altro da dire, come l'errore di `init.lisp`: l'editor parte con il log in
memoria soltanto, e chi cercasse il file dopo un crash saprebbe perché non
c'è.

#canvas(height: 9.2cm)[
  #lane(1.5cm, 0cm, 9.1cm, [`main.rs`], fill: accent.lighten(85%))
  #lane(5.2cm, 0cm, 9.1cm, [`create_global_env`], w: 3.2cm)
  #lane(8.9cm, 0cm, 9.1cm, [`EditorState`])
  #lane(11.7cm, 0cm, 9.1cm, [WorkManager], fill: accent.lighten(85%))
  #lane(14.6cm, 0cm, 9.1cm, [Lisp])

  #msg(1.5cm, 5.2cm, 1.2cm, [chiamata])
  #msg(5.2cm, 8.9cm, 1.65cm, [`EditorState::new()`])
  #msg(8.9cm, 11.7cm, 2.1cm, [`start`; `Highlighter`, `Prescanner`], colour: accent)
  #msg(5.2cm, 14.6cm, 2.6cm, [`bootstrap_vm`: radice + 86 primitive])
  #msg(5.2cm, 14.6cm, 3.1cm, [`lisp-path`, variabili di impostazione])
  #msg(5.2cm, 14.6cm, 3.6cm, [`install_primitives`, minibuffer, isearch])
  #seq-note(5.4cm, 3.85cm)[`init.lisp` scritto se manca]
  #msg(5.2cm, 14.6cm, 4.75cm, [`eval_file(init.lisp)` → i moduli])
  #msg(5.2cm, 11.7cm, 5.25cm, [`FileWatcher`, `AutoSaver`], colour: accent)
  #msg(5.2cm, 1.5cm, 5.75cm, [`(state, env)`], dash: "dashed")
  #msg(1.5cm, 8.9cm, 6.3cm, [`load_session`])
  #msg(1.5cm, 14.6cm, 6.85cm, [`finish_startup`: hook e file])
  #self-msg(1.5cm, 7.4cm, [`tui_main` o `gui_main`])
  #msg(1.5cm, 8.9cm, 8.6cm, [`save_session`, `shutdown`])
]

=== I passi di `create_global_env` <avvio>

+ `EditorState::new()` riempie la keymap globale con le poche associazioni
  scritte in Rust (`fill_default_keymaps`), crea ogni compartimento con il suo
  `Arc<RwLock<…>>`, avvia il WorkManager (`start`) e gli consegna i due lavori
  che girano sempre, `Highlighter` e `Prescanner`, che si svegliano quando un
  buffer o una grammatica cambiano.
+ `bootstrap_vm` crea l'ambiente radice con le 86 primitive di base e
  verifica l'interprete.
+ Ogni impostazione che l'editor legge (`editor/settings.rs`) riceve il suo
  valore iniziale, così che `(setq ...)` in una configurazione modifichi un
  valore che esiste già: per esempio `mouse-mode` (`nil`),
  `echo-message-timeout` (5), `max-echo-area-height` (0,25),
  `minibuffer-lines` (1),
  `window-separator` (`│`), `auto-save` (`t`) e `watch-file-interval` (3).
  `document_settings` dà a ognuna la documentazione che `C-h v` mostra.
  Vengono creati il modo `fundamental-mode` e il modo minore `read-only-mode`
  (@decisioni-buffer).
+ `install_primitives`, `install_minibuffer` e `install_isearch` registrano le
  primitive, i comandi, il modo `minibuffer-mode` e il modo `isearch-mode`.
+ `rsedit-path` riceve il percorso dell'eseguibile. Se il sistema non lo dà
  (`current_exe` fallisce), resta una stringa vuota, e il log e l'area dei
  messaggi dicono perché (@decisioni-avvio).
+ `set_search_paths` crea, se manca, la cartella `plugins` nella directory dei
  dati, vi cerca i plugin, li registra in
  `Loader`, vi scrive i moduli, i temi e le pagine dell'editor se il timbro
  non è quello di questo eseguibile (@dati-distribuiti) e dà il primo valore
  a `lisp-path` e a `theme-path`, calcolati da `search_paths`: la
  configurazione, poi i plugin, poi l'editor (@percorsi-moduli).
+ Se manca, `init.lisp` viene creato con `DEFAULT_INIT_LISP` (vedi sotto).
+ `load_init` valuta `init.lisp` con `eval_file`, e `init.lisp` carica i
  moduli Lisp con `require`. Un errore, di sintassi o di valutazione, ferma il
  resto del file ma non l'avvio: `load_init` lo scrive nel log e nell'area dei
  messaggi, e l'editor parte con ciò che è stato valutato prima
  (@decisioni-avvio). Un percorso di `init.lisp` che non è UTF-8 è detto
  allo stesso modo, e del file non viene valutato nulla: `load_init` risponde
  `false` senza chiamare `eval_file`. Solo ciò che fallisce prima,
  nell'ambiente stesso, è un errore di `create_global_env`, e `main` esce con
  un codice diverso da 0.
+ Il WorkManager riceve `FileWatcher` e `AutoSaver`, che a ogni passo leggono
  le loro impostazioni (`watch-file-interval`, `auto-save`,
  `auto-save-interval`). Il quinto lavoro, `SessionSaver`, lo avvia `main.rs`
  con `start_session_saver`, dopo aver letto la sessione (@memoria).

=== Le directory dell'editor <directory>

L'editor tiene cinque directory sue: quella della configurazione, con
`init.lisp`; quella dei dati, con ciò che si installa per l'editor invece di
scriverlo: i plugin, e i moduli, i temi e le pagine che l'editor stesso vi
scrive dall'eseguibile (@dati-distribuiti); quella della cache, con ciò che può rifare, come
il file di log: cancellarla non perde nulla che conti; e quella dello stato,
con ciò che ricorda da un avvio all'altro, oggi la sessione (@memoria):
cancellarla perde quel ricordo e nient'altro; e, solo su Unix, quella di
esecuzione, con i socket delle sessioni (@remoto-schermo) e quello delle
domande di ssh (@remoto-askpass), che vale finché i loro server sono vivi. Le trova `app_dir`, in
`paths.rs`: le si chiede una directory per ciò a cui serve (`AppDir::Config`,
`AppDir::Data`, `AppDir::Cache`, `AppDir::State`, `AppDir::Runtime`), e risponde con il suo
posto su questo sistema, creandola se manca e se `DirOptions::create` lo
chiede. La usano `create_global_env`, per `init.lisp` e i plugin, e
`main.rs`, per il log e la sessione, e il server delle sessioni per il suo
socket. Le cinque directory si trovano con la stessa regola:

#ref-table(
  columns: (1.15fr, 1.4fr),
  header: ([Fonte, in ordine di precedenza], [Directory]),
  [`RSEDIT_CONFIG_DIR`, `RSEDIT_DATA_DIR`, `RSEDIT_CACHE_DIR`, `RSEDIT_STATE_DIR`, `RSEDIT_RUNTIME_DIR`], [usata così com'è, su ogni sistema],
  [`XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME`, `XDG_STATE_HOME`, `XDG_RUNTIME_DIR` (solo Unix, e solo se assoluta)], [la variabile, con `rsedit` aggiunto in fondo],
  [il sistema], [su Windows `%APPDATA%\rsedit`, `%LOCALAPPDATA%\rsedit\data`, `%LOCALAPPDATA%\rsedit\cache` e `%LOCALAPPDATA%\rsedit\state`, e nessuna di esecuzione; altrove, macOS compreso, `$HOME/.config/rsedit`, `$HOME/.local/share/rsedit`, `$HOME/.cache/rsedit` e `$HOME/.local/state/rsedit`, e `/tmp/rsedit-UID`, con il numero dell'utente (`geteuid`), senza `HOME`],
)

Una variabile impostata ma vuota conta come non impostata. Quando nessuna
fonte risponde, `app_dir` dà `DirError::Undetermined`; gli altri errori sono
una directory che manca senza che si chieda di crearla (`NotFound`), un file
al suo posto (`NotADirectory`) e una creazione fallita (`CannotCreate`). Che
la directory si possa scrivere non viene controllato. Quella di esecuzione la
controlla invece `ensure_private_dir`: la crea `0700`, se manca e lo si
chiede, e la accetta solo se è dell'utente soltanto --- una directory e non
un collegamento simbolico a una (`symlink_metadata`), dell'utente che il
processo è, che il gruppo e gli altri non possono aprire ---; altrimenti
risponde `NotPrivate`, con il perché. La scelta tra le fonti,
`choose_dir`, riceve i valori invece di leggerli dall'ambiente: così i test
ne provano la precedenza senza scrivere nell'ambiente del processo, che tutti
i test vedono. `isolate_config_for_tests` dà invece a ogni processo di test
quattro directory sue, attraverso le quattro variabili `RSEDIT_*`. Quella di
esecuzione non è tra queste: i test del server passano a `Listening::bind` e
a `list_sessions` una directory loro, e solo il test di `AppDir::Runtime`
imposta `RSEDIT_RUNTIME_DIR`.

Sei decisioni:

+ *Su macOS, `~/.config` e `~/.cache`.* È lì che guarda chi usa un editor da
  terminale su un Mac: gli editor da cui arriva, Emacs con XDG, Neovim e
  Helix, tengono lì configurazione e cache, e `~/.local/state` lo stato. Scartato: `~/Library`, la
  convenzione delle applicazioni impacchettate.
+ *Su Windows la cache è locale.* `%APPDATA%` segue la persona da una
  macchina all'altra e viene copiato a ogni accesso. Una cache è proprio ciò
  che si può rifare, e quindi ciò che non va copiato: sta sotto
  `%LOCALAPPDATA%`.
+ *Lo stato ha una directory sua.* La storia dei prompt e i file recenti
  non sono configurazione, che la persona scrive e porta con sé, né cache:
  un programma che pulisce la cache non deve portarsi via ciò che l'editor
  ricorda. La specifica freedesktop ha `XDG_STATE_HOME` proprio per questo
  --- storia delle azioni, file usati di recente, stato da riprendere al
  riavvio --- e lì la tiene anche Neovim. Su Windows sta sotto
  `%LOCALAPPDATA%`, come la cache: è di questa macchina. Scartato: un file
  nella cache, dove «cancellarla non perde nulla che conti» non sarebbe più
  vero.
+ *Su Windows le variabili `XDG_*` non contano.* Le imposta solo chi si porta
  dietro un'abitudine di Unix; preferirle alla risposta del sistema metterebbe
  la configurazione dove nessun programma Windows la cerca.
+ *La directory di esecuzione è dell'utente soltanto.* Chi apre il socket di
  una sessione scrive nell'editor di un altro, e quindi esegue comandi come
  lui; e `/tmp`, dove la directory sta quando `XDG_RUNTIME_DIR` manca, la
  possono scrivere tutti: un altro utente potrebbe crearla prima, o metterci
  un collegamento a una sua. `ensure_private_dir` la crea `0700` e la
  controlla ogni volta --- non un collegamento, dell'utente, chiusa al gruppo
  e agli altri ---, e il server non parte se non lo è. Il costo è `geteuid`
  dichiarata a mano, senza il crate `libc`, e una directory aperta dalla
  persona stessa rifiutata invece che corretta. Scartato: correggere i
  permessi, che su una directory d'altri non si può e su un collegamento
  cambierebbe la directory a cui porta; fidarsi della `umask`.
+ *Ogni processo di test ha le sue directory.* Costruire un editor crea la
  directory della configurazione e valuta ciò che contiene: sotto la `HOME` di
  chi lancia i test scriverebbe lì la sua configurazione, e alcuni test
  spostano `HOME`, che vale per tutto il processo mentre i test girano in
  parallelo. `isolate_config_for_tests` punta configurazione, dati, cache e
  stato a quattro directory temporanee del processo, una volta sola e prima
  del primo editor, attraverso le quattro variabili `RSEDIT_*`: senza quella dei dati, i
  plugin di chi lancia i test entrerebbero in `lisp-path`. È la porta di una
  persona, così i test
  passano da `app_dir` invece di aggirarla. È pubblica per i test del crate
  binario, che il `cfg(test)` di una libreria non raggiunge. Toglie anche i
  moduli dell'editor da `lisp-path`: ogni test parte senza moduli, qualunque
  cosa chieda il suo `init.lisp`, come quando un binario di test non aveva
  `data/lisp` accanto; temi e pagine vengono scritti come per una persona,
  nella directory dei dati del processo.

=== I dati distribuiti con l'editor <dati-distribuiti>

I moduli Lisp, i temi e le pagine del manuale stanno dentro l'eseguibile.
`build.rs` scrive in `OUT_DIR/shipped_data.rs` la tabella `FILES`: ogni file
con il percorso a cui va scritto sotto la directory dei dati, `/` tra le
parti, e i suoi byte presi con `include_bytes!`; più `STAMP`, la versione e
un hash FNV-1a di ogni percorso e di ogni byte. L'indice delle funzioni
dell'interprete, `risp::BASE_FUNCTION_INDEX`, diventa
`man/risp-base-index.txt`. Accanto all'eseguibile non va più nulla: basta
copiarlo. Gli agenti per le altre macchine, con la feature
`embedded-agents`, stanno anch'essi nell'eseguibile, ma in una tabella del
front-end, che `main` passa al nucleo, e non si scrivono mai su disco
(@remoto-distribuzione).

A ogni avvio `set_search_paths` chiama `shipped_data::ensure_in` sulla
directory dei dati, che legge soltanto il file del timbro, `.shipped-data`.
Se manca o dice altro, `write_out` scrive tutto in una cartella
`.staging-<pid>-<n>`, toglie il timbro, mette ognuna delle cartelle `PARTS`
--- `lisp`, `themes`, `man` --- al posto di quella in uso, spostata prima in
`.old-<pid>-<n>`, e scrive il timbro per ultimo. Le altre cartelle della
directory dei dati, `plugins` tra queste, restano come sono. Se la scrittura
fallisce il log lo dice, e l'editor usa ciò che c'è. `--restore-data`, sulla
riga di comando, chiama `restore_data`, che scrive tutto qualunque cosa dica
il timbro, ed esce prima di costruire un editor.

Cinque decisioni:

+ *Le cartelle sono dell'editor.* Vengono sostituite intere, con ciò che
  contengono: i moduli e i temi della persona vanno nella configurazione,
  che viene prima in `lisp-path` e in `theme-path` e li nasconde. Scartato:
  lasciare la cartella alla persona, che a ogni aggiornamento chiederebbe di
  capire quali file ha cambiato --- un manifesto di hash, le versioni nuove
  messe accanto --- per ottenere ciò che la configurazione già dà.
+ *Scritti su disco, e non letti dall'eseguibile.* Il loader, `SourceMap`,
  `data-directory`, le pagine del manuale e il salto a una definizione
  lavorano su file veri, e la persona può leggere i moduli con qualunque
  strumento. Scartato: una sorgente virtuale in `lisp-path`, che avrebbe
  chiesto a tutti questi di conoscerla.
+ *Si legge solo il timbro.* All'avvio costa un file di poche decine di byte;
  il primo avvio, o il primo dopo un aggiornamento, scrive circa 1,2 MB. Un
  file rovinato sotto un timbro giusto non viene visto: lo ripara
  `--restore-data`. Scartato, per ora: confrontare l'hash di ogni modulo
  quando si carica.
+ *Il timbro per ultimo.* Viene tolto prima di sostituire qualcosa e scritto
  solo quando tutto è al suo posto: un avvio interrotto a metà non lascia un
  timbro, e il successivo riscrive tutto. Le cartelle di lavoro più vecchie
  di un'ora sono di un avvio interrotto, e il successivo le cancella; una più
  giovane può essere di un altro editor che parte nello stesso momento. Due
  editor dello stesso processo scrivono uno dopo l'altro, sotto `WRITING`; due
  processi che partono insieme scrivono gli stessi dati, e `swap_in` riprova
  se l'altro ha messo la sua cartella nel frattempo.
+ *L'emergenza è sulla riga di comando.* Se i moduli di `base` sono rovinati,
  i comandi Lisp che li userebbero non ci sono: `--restore-data` lavora in
  Rust, prima di qualunque valutazione.

=== La memoria tra un avvio e l'altro <memoria>

L'editor ricorda cinque cose da un avvio al successivo: le risposte date a
ogni prompt, i file visitati, dal più recente, dove era il punto in ognuno, le
tab, e i valori che il codice Lisp vi tiene per nome. Stanno in tre compartimenti
--- le risposte in `History`, i file e le posizioni in `Visits`, i valori in
`KeptValues` --- e su disco in un file solo, `session`, nella
directory dello stato (@directory). `load_session` lo legge in `main.rs` dopo
`create_global_env` e prima dei file della riga di comando; `save_session` lo
scrive all'uscita, da `ShutDownOnExit`, e mentre l'editor gira lo scrive
`SessionSaver` (`jobs/session_saver.rs`), ogni `session-save-interval`
secondi. Lettura e scrittura stanno in `editor/session.rs`; ciò che registra una visita e una posizione, in
`editor/visits.rs`; le due primitive dei valori, in `primitives/session.rs`.

#ref-table(
  columns: (2.6cm, 1.9cm, 1fr, 3.3cm),
  header: ([Che cosa], [Dove], [Quando si registra], [Impostazione]),
  [Le risposte ai prompt], [`History`], [`minibuffer-confirm`, con `History::remember`, come in ogni avvio (@minibuffer).], [`save-history`],
  [I file recenti], [`Visits`], [`find-file`, anche per un file già aperto o che non esiste, e `write-file` verso un percorso nuovo: `record_visit` mette il percorso in testa e taglia la lista a `recent-files-length`.], [`recent-files-length`],
  [Le posizioni], [`Visits`], [`close_buffer`, per il buffer che si chiude, e `save_session`, per ogni buffer aperto con un file: `record_place`. Un punto all'inizio toglie la voce invece di scriverla.], [`save-place`],
  [I valori per nome], [`KeptValues`], [`set-session-value`, che scrive il valore con `write_readable` di risp e tiene il testo; `nil` toglie il nome. `session-value` rilegge il testo con `Parser::for_data`, senza valutarlo.], [---],
  [Le tab], [`KeptValues`, sotto `tabs`], [`session_to_save`, con `tabs_text`: per ogni tab, nell'ordine della barra, il nome, se è la scelta e i dati che `write_readable` scrive; solo quando il testo è cambiato da quello che questo editor ha letto o scritto (`EditorState::session_tabs`). `restore_tabs` le rifà in `load_session`.], [`save-tabs`],
)

Una posizione torna in `new_buffer`: `place_for` dà il punto ricordato per il
file, e `goto_offset` ve lo porta, troncato alla fine del testo, prima che il
buffer entri nella tabella e che girino i suoi hook. La finestra lo segue al
primo disegno, come segue ogni punto (@finestre).

Il file è di testo, una voce per riga, dopo un'intestazione con la versione:

#block(breakable: false)[
```text
rsedit-session 1
history	M-x	find-file
history	M-x	grep
recent	/home/me/notes.txt
place	/home/me/notes.txt	1842
value	my-directories	("/home/me/src" "/home/me/notes")
```
]

I campi sono separati da un tab; la barra rovesciata, il tab, l'a capo e il
ritorno carrello dentro un campo si scrivono `\\`, `\t`, `\n` e `\r`, e una
barra davanti a qualunque altra cosa vale per sé. Le voci di ogni lista
vanno dalla più recente, e le chiavi della storia e i nomi dei valori in
ordine alfabetico (`History::rings`, `KeptValues::all`), così che due
scritture dello stesso stato diano lo stesso file. Il testo di un valore non
si controlla alla lettura del file: un testo che non si rilegge fa rispondere
a `session-value` il suo DEFAULT, e lo dice nel log. `Session::parse` non legge un file la cui prima riga non sia
l'intestazione, e lo dice nel log; salta, contandole, le righe che non
capisce, un tipo che non conosce compreso. Un file che manca, o una
directory che manca, è il primo avvio, e non dice nulla.

`load_session` restituisce ciò che legge come dicono le impostazioni in quel
momento, cioè dopo `init.lisp`: con `save-history` a `nil` la storia letta si
scarta, con `save-place` a `nil` le posizioni, con `save-tabs` a `nil` le
tab. Le tab tornano solo se l'editor ha ancora la sola tab con cui parte, e
senza dati: un `init.lisp` che ne fa di sue le tiene. `restore_tabs` rinomina
la prima, aggiunge le altre nell'ordine, dà a ciascuna i suoi dati e crea le
finestre delle tab nascoste sul buffer corrente. Poi porta in vista la tab
scelta, senza hook. Le disposizioni e i file non tornano. `History::restore` e
`Visits::restore` mettono ciò che arriva dal file #emph[dietro] a ciò che
l'avvio conosce già, e un percorso già noto tiene la voce più nuova; i limiti
sono `history-length`, `recent-files-length` e `PLACES_LIMIT`, 400
posizioni. `KeptValues::restore`, invece, mette il valore del file al posto
di quello che il nome aveva.

Ogni scrittura passa da `write_session`, che fonde prima di scrivere. Tre
sessioni entrano nel conto: la #emph[nostra], ciò che l'editor sa ora
(`session_to_save`, che registra le posizioni dei buffer aperti e copia le
tre liste e i valori uscendo da ogni lock); la #emph[loro], il file com'è adesso sul
disco; e la #emph[base], il file com'era l'ultima volta che questo editor lo
ha letto o scritto, tenuta in `EditorState::session_base`. `Session::news` dà
ciò che la loro ha e che né la base né la nostra hanno: è ciò che un altro
editor ha aggiunto nel frattempo. Ciò che sta nella base e non nella nostra è
stato dimenticato qui, e non torna. Un valore è una novità quando la loro lo
ha diverso dalla base e la nostra lo ha uguale: è cambiato là e non qui. Le novità entrano nei compartimenti con
`restore_session`, dietro a ciò che l'editor sa, come alla lettura; poi la
sessione, rifatta, si scrive con `write_atomically` (@file-su-disco) e
diventa la base. Se il testo da scrivere è quello che il file ha già, non si
scrive nulla. Il `Mutex` della base resta preso per tutta la scrittura: ce
n'è una alla volta, quella dell'uscita o quella del lavoro.

`SessionSaver` è un lavoro del WorkManager (@lavori-editor) che l'host avvia
con `start_session_saver`, passandogli la directory dello stato. A ogni passo
consegna `write_session` a un thread delle operazioni sui file
(`start_file_io`, corsia `Recovery`), perché il disco non stia
sull'esecutore, e dorme `session-save-interval` secondi; con `nil`, o un
numero sotto 1, resta parcheggiato e rilegge l'impostazione ogni minuto. Un
errore va nel log una volta, finché una scrittura non riesce. `save_session`,
all'uscita, lo scrive sempre: l'editor sta uscendo, e non c'è un'area dei
messaggi da leggere.

Le decisioni:

+ *In Rust, non in un modulo Lisp.* La storia sta già in un compartimento, e
  la fusione con ciò che scrive un altro editor tocca le tre liste e i valori
  insieme, sotto il lock della base. In Lisp resta ciò che è politica:
  `recent-files`, il modulo del comando che riapre un file
  (@mod-recent-files).
+ *Un formato a righe.* Si scrive e si rilegge senza interprete, una riga
  rovinata si perde da sola, e una riga di un tipo che una versione futura
  aggiunga si salta invece di fermare la lettura. Scartato: JSON o un formato
  binario, che chiederebbero una dipendenza per tre liste di stringhe.
+ *All'uscita, e a intervalli se è cambiata.* Scrivere a ogni comando
  metterebbe il disco sul percorso dei tasti. Un lavoro di sfondo ogni minuto
  costa una lettura del file e un confronto, e scrive solo quando il testo
  sarebbe diverso: così un editor ucciso, o fermato da un panic, perde al più
  l'ultimo intervallo e non l'intera sessione. Il lavoro lo avvia l'host e non
  `create_global_env`, per la stessa ragione per cui l'host legge la sessione:
  i test costruiscono editor in parallelo nella stessa directory di stato.
+ *Non durante un panic.* Un panic può lasciare un buffer a metà di una
  modifica, e un secondo panic dentro un `Drop`, durante lo srotolamento,
  interrompe il processo prima che `shutdown` scriva nel file le ultime
  righe del log. Il log di un crash vale più della sessione:
  `ShutDownOnExit` salta `save_session` quando `std::thread::panicking`
  risponde sì.
+ *La legge `main.rs`, non `create_global_env`.* Dopo `init.lisp`, così che
  le impostazioni dicano già la loro, e prima dei file della riga di comando,
  che si aprono dove erano stati lasciati. Fuori da `create_global_env`
  perché i test costruiscono editor in parallelo nella stessa directory di
  stato isolata: uno che leggesse la sessione scritta da un altro vedrebbe
  risposte e file che non sono suoi. I test della sessione chiamano
  `load_session` e `save_session` con una directory propria.
+ *Fusione a tre, con la base.* Due editor aperti insieme scrivono lo stesso
  file, e ognuno deve tenere ciò che l'altro ha imparato senza far tornare
  ciò che lui stesso ha dimenticato. Con due sole sessioni, la nostra e il
  file, le due cose non si distinguono: un file che `clear-recent-files` ha
  tolto è, nel file, uguale a uno che un altro editor ha appena aperto. La
  base lo dice: nuovo è ciò che il file ha e la base no. Scartato: unire
  sempre il file alla nostra, che rende impossibile dimenticare.
+ *Le novità entrano nell'editor, non solo nel file.* Se restassero solo nel
  file, alla scrittura dopo sarebbero nella base e non nella nostra, cioè
  «dimenticate», e sparirebbero. Entrando nei compartimenti diventano nostre,
  e come effetto la storia dei prompt e i file recenti si condividono tra gli
  editor aperti, con al più un intervallo di ritardo.
+ *Dietro a ciò che si sa.* Ciò che arriva da un altro editor si mette dopo
  ciò che questo conosce, come alla lettura, anche quando è più recente: il
  file non porta l'ora di ogni voce, e aggiungerla cambierebbe il formato per
  un ordine che conta poco. Il prezzo è nel manpage `session`, nei limiti.
+ *Senza un lock sul file.* Leggere, fondere e scrivere non è atomico tra due
  processi: due editor che scrivono nello stesso istante possono perdere
  ciascuno la scrittura dell'altro. Ma ognuno tiene in memoria ciò che ha
  scritto, e alla scrittura dopo lo rimette: si perde solo ciò che aveva un
  editor uscito in quell'istante. Un file di lock andrebbe tolto anche dopo
  un crash, e porterebbe un caso da gestire più raro di quello che evita.
+ *Ciò che uno dimentica, un altro lo ricorda.* Una voce tolta in un editor
  è ancora nell'altro, che la riscrive, e il primo la riprende come novità.
  Per dimenticare davvero bisogna che lo facciano tutti gli editor aperti:
  propagare le cancellazioni chiederebbe di scriverle nel file.
+ *La posizione prima degli hook.* Un `find-file-hook` vede il punto dove il
  file era stato lasciato e, se lo sposta, ha l'ultima parola. La posizione è
  in caratteri, come ogni posizione dell'editor; un file accorciato si apre
  alla fine.
+ *Leggibile solo da chi lo possiede.* La storia contiene ciò che si è
  scritto a ogni prompt, i comandi di `M-!` compresi. Un file `session` nuovo
  nasce vuoto con i permessi `0600`, su Unix, prima della scrittura
  atomica, che dà al file nuovo i permessi di quello che sostituisce; uno che
  c'è già tiene i suoi.
+ *Un valore si scrive quando lo si dà.* `set-session-value` lo scrive
  subito con `write_readable`, e il compartimento tiene testo. Così un valore
  che non si può scrivere --- una funzione, un atomo --- si rifiuta a chi lo
  dà, con lo stesso segnale di `prin1-to-string`, e non un minuto dopo nel
  lavoro di sfondo, dove nessuno legge l'errore; nessun valore Lisp passa al
  thread che scrive il file; e la fusione confronta stringhe. Si rilegge con
  `Parser::for_data`, la `read` di risp, che non valuta: ciò che un altro
  processo ha scritto non si esegue. Scartato: tenere il valore e scriverlo
  a ogni salvataggio.
+ *I valori si fondono per nome, a tre vie.* Per le posizioni basta che la
  nostra vinca quando ha il percorso, perché la nostra registra sempre il
  punto di ora. Un valore, invece, un editor lo tiene anche senza toccarlo: se
  la nostra vincesse sempre, un editor che non lo ha mai cambiato
  riscriverebbe a ogni intervallo quello vecchio sopra quello nuovo
  dell'altro. Con la base si vede chi lo ha cambiato: se l'ha cambiato solo
  l'altro, si prende il suo; se l'hanno cambiato tutti e due, ognuno tiene il
  proprio finché l'ultimo scritto non arriva all'altro. Un nome tolto con
  `nil` non si propaga, come una voce dimenticata.
+ *Alla lettura vince il file.* La sessione si legge dopo `init.lisp`, e un
  modulo che chiede il suo valore mentre si carica non lo trova ancora. Se
  vincesse il valore di questo avvio, un modulo che in quel momento scrive un
  valore iniziale cancellerebbe per sempre quello dell'avvio precedente. Il
  manpage `session` dice di leggere i valori nel comando che li usa.
  Scartato: un hook che giri dopo la lettura, che nessun modulo chiede ancora.
+ *Le posizioni hanno un tetto loro.* Una posizione serve anche per un file
  uscito dalla lista dei recenti, e `recent-files-length` a 0 non deve
  cancellarle: `PLACES_LIMIT` è fisso, come `save-place-limit` in Emacs.

=== Il file `init.lisp` predefinito

Il file `init.lisp` predefinito chiede un modulo solo, `default-configuration`
(@mod-default-configuration), che dichiara i moduli distribuiti con
`use-package`. Imposta `dired-sort` a `'type` e accende `mouse-mode` e
`menu-bar-mode`. L'utente scrive le sue impostazioni dopo quella riga.
Ogni modulo carica le proprie dipendenze (@moduli-lisp).

Il file viene scritto solo se manca, e da allora è dell'utente. Ciò che
l'editor distribuisce sta in `default-configuration`, che arriva con ogni
versione: un modulo aggiunto dopo arriva a un `init.lisp` che lo chiede. Uno
scritto prima di quel modulo, che chiede ogni modulo per nome, va aggiornato a
mano una volta, o sostituito con la riga sola. Un file ancora più vecchio, con
`(eval-file "dired")`, funziona ancora: `lisp-path` nomina
le tre cartelle dei moduli, ed `eval-file` cerca un nome nudo in ognuna.

=== `eval_file`

`eval_file(nome, env)`, in `editor/loader.rs`, cerca prima `nome` come
percorso. Se non esiste e il nome non contiene `/`, `\` o `.`, cerca
`nome.lisp` in ogni directory di `lisp-path`, in ordine. Il contenuto viene
valutato da `eval_source` dentro uno scope di carburante (`begin_command`),
con il file annotato in `Loader` come quello da cui viene un `provide`, e
`eval_forms` lo legge una forma alla volta, come `load` in Emacs: ogni forma è
valutata alla radice della catena di ambienti (`top_level`) prima che si legga
la successiva. Un file mancante produce una riga di log e il valore `nil`. Lo
valuta ogni volta: è `require` a caricare una volta sola, e legge il file con
lo stesso `eval_source`.

#estratto("editor/loader.rs")[
```rust
loop {
    match parser.next() {
        Ok(form) => {
            // la riga dove finisce la forma letta, dalla mappa del sorgente
            read_to = map.locate(items).end_line;
            last = eval(&form, top_level(env), self)?;
        }
        Err(ParserError::VoidExp) => return Ok(last),   // fine del testo
        Err(why) => return Err(syntax_error(path, read_to, why)),
    }
}
```
]

Il primo errore, di sintassi o di valutazione, ferma il file da quel punto e
risale come errore; le forme prima di lui restano valutate. Un errore di
sintassi nomina il file e la riga dopo la quale comincia la forma che non si
legge (`… does not parse: a ) that closes nothing, in the form after line
2`): il lettore lo trova solo finendo quella forma, e la riga dove è finita la
precedente è quella che la mappa del sorgente conosce. Un commento sull'ultima
riga, con o senza a capo, non nasconde nulla. Fino alla correzione di AVV-2 il
file veniva avvolto in `(progn …)` e letto come una forma sola: una parentesi
di troppo chiudeva la `progn` e il resto del file non veniva letto, una che
mancava, o un commento finale senza a capo, lo rendevano illeggibile, e
`eval_file` restituiva `nil` senza dire nulla.

`eval_forms` distingue la fine del testo da un errore con un `match` sulle
varianti di `ParserError`, che risp esporta insieme a `Parser`. `syntax_error`
dice in parole le parentesi e le stringhe che non si chiudono, o che non
chiudono nulla; le altre varianti, più rare, con il loro nome.

=== Le decisioni <decisioni-avvio>

+ *I due lessici partono con l'editor.* L'evidenziatore e la prescansione
  sono sottomessi in `EditorState::new`, prima che esista un modo: un lavoro
  che aspetta un cambiamento non costa nulla, e uno mai avviato costerebbe un
  file senza colori e senza una ragione detta. Sono sottomessi una volta sola,
  e uno che va in panic si risottomette da sé (@lavori-editor).
+ *I due osservatori partono dopo `init.lisp`.* Il controllo dei file e il
  salvataggio automatico leggono le loro impostazioni a ogni passo, e sono
  sottomessi dopo la configurazione: ciò che dice conta dalla prima occhiata.
+ *Un errore in `init.lisp` ferma il file, non l'editor.* Come in Emacs con
  `--debug-init` spento: le forme prima dell'errore restano valutate, quelle
  dopo no, e l'editor parte. Un editor che non parte lascia senza lo
  strumento con cui correggere il file. L'errore va nell'area dei messaggi,
  dove si vede subito, e nel log con il nome del file e la traccia delle
  chiamate; il log, ancora in memoria, finisce nel file che `main` apre
  subito dopo. Scartato: valutare ogni forma anche dopo un errore, che
  porterebbe avanti una configurazione a metà con errori a catena.
+ *Un percorso che manca o non è UTF-8 non ferma l'avvio.* Per la stessa
  ragione: un eseguibile di cui il sistema non dà il percorso lascia vuoto
  `rsedit-path`, che all'avvio nessuno legge; una directory della
  configurazione con un nome che non è UTF-8, come una home su Unix può
  averne, fa partire l'editor senza `init.lisp`. In tutti e due i casi
  l'area dei messaggi e il log dicono perché. Scartato: valutare lo stesso
  quell'`init.lisp`, che chiederebbe a `eval_file`, e con lui a
  `expand_path`, un percorso invece di una stringa, per un caso solo.
+ *Il file predefinito carica moduli e imposta variabili, niente di più.* I
  moduli che chiede non sono sempre presenti --- un binario di test non li
  ha accanto, e `require` registra il modulo mancante e risponde nil ---:
  senza di loro `defcommand` non è una macro, una forma che la usa diventa
  una chiamata qualunque, e il resto di `init.lisp` non viene valutato. Un comando sta in un modulo o in Rust. È una stringa
  grezza, dove una barra rovesciata è una barra rovesciata; ed è una costante
  con un nome, perché un test la valuti in un ambiente nudo.
+ *Un file si valuta alla radice dell'ambiente.* Un `defun`, un `defvar` o il
  `setq` di un nome nuovo legano nell'ambiente in cui sono valutati, e dentro
  una funzione se ne vanno con lei. `eval_file` valuta alla radice
  (`top_level`), da dovunque venga la chiamata: un modulo caricato da una
  funzione, o con `M-:`, definisce ciò che definirebbe `init.lisp`.

== Il ciclo degli eventi della TUI <ciclo-tui>

`tui_main` (`src/tui/mod.rs`) disegna un `Backend` (@remoto-schermo):
`Local`, l'editor del processo, o `Remote`, una sessione a cui il client è
attaccato; ciò che segue è uguale per entrambi. Attiva la modalità raw e
l'incolla «bracketed», rileva la profondità di colore (`COLORTERM`, `TERM`),
avvia l'editor su di sé con `FrontEnd::start` (@front-end) --- dichiara le
capacità, dà le dimensioni iniziali con `first_size`, per `Local`
`frame-width` e `frame-height`, e registra la callback --- e poi gira finché
`is_running()` è vero. Il ciclo aspetta su un canale solo, che porta due generi di risveglio
(`Wakeup`): gli eventi del terminale, che un thread lettore («terminal input»,
avviato da `read_terminal`) legge con `read()` e manda nel canale, e la notizia
che un lavoro di sfondo ha cambiato qualcosa, che l'editor dà alla callback
registrata con `on_background_change`.

#canvas(height: 9.6cm)[
  #node(4.2cm, 0.45cm, 7.6cm, 0.7cm, [cattura del mouse = `mouse_mode()`?])
  #carrow((4.2cm, 0.8cm), (4.2cm, 1.25cm))
  #node(4.2cm, 1.65cm, 7.6cm, 0.8cm, [se `dirty`: `snapshot` (lock, niente I/O)\ poi `render_frame` se `forced` o diversa])
  #carrow((4.2cm, 2.05cm), (4.2cm, 2.5cm))
  #node(4.2cm, 2.95cm, 7.6cm, 0.9cm, [attesa = min(`next_redraw_in`, `drag_scroll_in`)\ `None` → `recv()` senza limite])
  #carrow((4.2cm, 3.4cm), (4.2cm, 3.95cm))
  #node(4.2cm, 4.35cm, 7.6cm, 0.8cm, [`recv_timeout(attesa)`: arriva qualcosa prima?])
  #carrow((8.0cm, 4.35cm), (10.1cm, 4.35cm), label: [no], dy: -7pt)
  #node(12.9cm, 4.35cm, 5.4cm, 0.8cm, [`tick()`; `dirty = true`])
  #carrow((4.2cm, 4.75cm), (4.2cm, 5.3cm), label: [sì], dx: 10pt)
  #node(4.2cm, 5.7cm, 7.6cm, 0.8cm, [`Wakeup::Terminal(evento)`], fill: accent.lighten(85%))
  #note(8.3cm, 5.55cm)[`Wakeup::Background`: in cima, senza `dirty`]
  #carrow((2.2cm, 6.1cm), (1.4cm, 6.75cm))
  #carrow((3.6cm, 6.1cm), (3.6cm, 6.75cm))
  #carrow((5.0cm, 6.1cm), (6.0cm, 6.75cm))
  #carrow((6.4cm, 6.1cm), (8.6cm, 6.75cm))
  #node(1.4cm, 7.35cm, 2.6cm, 1.1cm, [tasto (solo\ `Press`)\ `handle_key_event`])
  #node(4.0cm, 7.35cm, 2.4cm, 1.1cm, [`Resize`\ `resize`])
  #node(6.5cm, 7.35cm, 2.4cm, 1.1cm, [`Paste`\ `handle_paste`])
  #node(9.4cm, 7.35cm, 3.2cm, 1.1cm, [mouse\ `handle_mouse_event`\ (solo se agisce)])
  #note(0.3cm, 8.1cm)[ogni ramo, tranne un mouse ignorato, imposta `dirty` e `forced` e torna in cima]
  #note(0.3cm, 8.6cm)[il thread lettore manda ogni evento nel canale; la callback di `on_background_change`, un `Background`]
  #segment((15.6cm, 4.35cm), (15.9cm, 4.35cm))
  #segment((15.9cm, 4.35cm), (15.9cm, 0.45cm))
  #carrow((15.9cm, 0.45cm), (8.0cm, 0.45cm))
]

Il cuore del ciclo, senza la gestione della cattura del mouse:

#estratto("../../src/tui/mod.rs")[
```rust
while editor.is_running() {
    if dirty {
        let (cols, rows) = terminal::size()?;
        // le righe delle barre dei menu e delle tab non sono del frame
        let next = editor.snapshot(cols as usize, (rows - top) as usize); // lock
        if let Some(request) = next.menu.clone() {
            menus = Some(open_requested(request, &next, top, (cols as usize, rows as usize)));
            forced = true;
        }
        if forced || next != frame || next.clipboard.is_some() {
            render_frame(&next, depth, bars, menus.as_ref())?;         // I/O, niente lock
        }
        frame = next; dirty = false; forced = false;
    }
    let wake = [editor.next_redraw_in(&frame), editor.drag_scroll_in()]
        .into_iter().flatten().min();
    let wakeup = match wake {
        Some(remaining) => match inbox.recv_timeout(remaining) {
            Ok(wakeup) => wakeup,
            Err(RecvTimeoutError::Timeout) => {
                editor.tick();       // l'attesa è scaduta: callback dovute, scorrimento
                dirty = true;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        },
        None => match inbox.recv() { Ok(wakeup) => wakeup, Err(_) => break },
    };
    let event = match wakeup {
        Wakeup::Background => continue,     // in cima: l'editor ridice quanto aspettare
        Wakeup::Terminal(event) => event?,
    };
    match event {
        Event::Key(k) => match translate_key(k) {
            Some(ev) => if k.kind == KeyEventKind::Press {
                match menus.as_mut().map(|open| open.key(&ev, screen)) {
                    Some(outcome) => { /* chiude i menu; Run(id) → run_menu_item */ }
                    None => editor.handle_key_event(ev),
                }
                dirty = true; forced = true;
            },
            None => editor.log_diagnostic(/* "no translation for the key" */),
        },
        Event::Resize(w, h) => {
            editor.resize(w as usize, h as usize); dirty = true; forced = true;
        }
        Event::Paste(text) => {
            editor.handle_paste(text); dirty = true; forced = true;
        }
        Event::Mouse(m) => { /* ai menu aperti, alla barra sulla riga 0,
                                altrimenti translate_mouse con la riga meno top
                                e handle_mouse_event, solo se agisce */ }
        _ => (),
    }
}
```
]

Quattro dettagli contano. Il frame si compone solo se qualcosa è successo
(`dirty`), e si disegna solo se è diverso da quello sullo schermo, o se
qualcosa è stato fatto dall'utente (`forced`), o se porta testo per gli appunti.
L'attesa è guidata dall'editor: se nulla è in sospeso `next_redraw_in` risponde
`None` e il ciclo si blocca sul canale senza consumare CPU. Un `Background` non
sporca nulla: riporta il ciclo in cima, dove `next_redraw_in` vede il
cambiamento e risponde con il tempo che manca a un turno dall'ultimo frame; poi
l'attesa scade, e `tick` e il frame seguono come per il tempo. E `tick` viene
chiamato solo quando l'attesa scade, non a ogni giro.

La cattura del mouse segue `mouse-mode` a ogni giro, prima del frame:
`mouse-mode-toggle` vale dal clic dopo. Allo stesso modo `menu-bar-mode` e
`tab_bar_shown` decidono a ogni giro quante righe in cima sono delle barre
(`Bars`, `top` in tutto, da zero a due): la barra dei menu ha la prima, la
barra delle tab quella sotto (@barra-tab). Il frame si compone e si
ridimensiona per le righe che restano, si disegna da `top` in giù, e un
evento del mouse arriva al core con la riga meno `top`; uno sulla riga della
barra delle tab diventa una `TabBarAction`. Mentre un menu è aperto (`OpenMenus`, @menu), i tasti e il mouse
vanno a lui e non all'editor. `translate_key` traduce anche Canc,
Ins, Inizio, Fine, PagSu, PagGiù e i tasti funzione; un tasto che non sa
tradurre, come Stamp, viene soltanto registrato nel log. Shift con un carattere diventa la maiuscola; `BackTab`
diventa `Tab` con Shift. Gli altri eventi del terminale, come il focus, si
ignorano.

Il terminale è preso da una guardia, TakenTerminal, che entra nello schermo
alternativo, come ogni programma a tutto schermo, e il cui Drop disattiva la
cattura del mouse e l’incolla, mostra il cursore, torna allo schermo
principale, con ciò che il terminale mostrava prima che l'editor partisse, e
lascia la modalità raw: all’uscita normale come a un errore di I/O o a un
panic. Un panic sul thread che disegna restituisce il terminale già nel hook,
prima che il messaggio venga stampato. Il thread lettore non si aspetta: finisce al primo errore,
o al primo evento dopo che il ciclo se n'è andato.

=== Le decisioni <decisioni-tui>

+ *Un thread che legge il terminale, e un canale.* crossterm sa aspettare un
  evento con un limite, ma nessuno può interrompere quell'attesa da un altro
  thread: un lavoro di sfondo che cambia un buffer, un file ricaricato,
  resterebbero fuori dallo schermo fino al tasto dopo. Con il canale il ciclo
  aspetta una cosa sola, e sia il terminale sia l'editor possono svegliarlo.
+ *Un evento che non cambia nulla non compone un frame.* Un terminale che
  riporta il mouse manda decine di movimenti al secondo: comporre e disegnare
  per ognuno costerebbe e farebbe sfarfallare lo schermo.
+ *Dopo un'azione dell'utente si disegna anche un frame uguale.* Un altro
  programma può aver scritto sul terminale, e un tasto è il modo naturale di
  ripararlo. Un frame composto perché il tempo è passato si disegna solo se è
  diverso: il controllo dei file ogni pochi secondi e un lavoro ogni 40 ms non
  ridisegnano uno schermo fermo.
+ *La cattura del mouse si ricontrolla a ogni giro.* `mouse-mode` è una
  variabile che il Lisp cambia quando vuole; seguendola a ogni giro il
  cambiamento vale subito, e un terminale non resta a riportare il mouse a un
  editor che non lo vuole.
+ *L'incolla è un evento solo.* Con l'incolla «bracketed» il testo arriva tutto
  insieme e diventa `insert-pasted-text`: un passo di undo, gli hook una volta,
  nessuna parentesi chiusa da `electric-pair` a ogni apertura. È anche l'unica
  strada da cui gli appunti di sistema entrano nella TUI.
+ *Gli eventi che l'editor non conosce si ignorano.* Il focus e ciò che un
  terminale riporta oltre ai tasti, al mouse, all'incolla e alle dimensioni non
  sono un errore: un ciclo che li rifiutasse si fermerebbe per un evento che
  nessuno ha chiesto.

// ===========================================================================
= Lo stato: `EditorState` e i compartimenti <stato>
// ===========================================================================

== La facciata

`EditorState<B: BufferTrait>` è una struttura di `Arc`: clonarla costa poco e
ogni clone vede lo stesso stato. I suoi campi sono privati, e ognuno è un
#emph[compartimento] di `managers/` sotto un `RwLock`, un dato piccolo con un
lock o un atomico proprio, o il WorkManager. La tabella dà i tipi senza l'`Arc`
che li condivide.

#ref-table(
  columns: (3.7cm, 5.0cm, 1fr),
  header: ([Campo], [Tipo], [Contenuto]),
  [`buffers`], [`RwLock<Buffers<B>>`], [Tabella nome → `Arc<RwLock<Buffer>>`, buffer corrente, ordine di recente uso.],
  [`windows`], [`RwLock<Windows>`], [Albero delle finestre affiancate, finestre flottanti, focus, prossimo id, trascinamento, ultimo clic.],
  [`modes`], [`RwLock<Modes<B>>`], [Registro dei modi, maggiori e minori, regole dei modi minori, keymap globale, completamenti globali, modi per estensione, keymap transitoria, tasti di ripetizione, hook globali.],
  [`commands`], [`RwLock<Commands<B>>`], [Registro dei comandi, pila dei comandi in attesa di argomenti, argomento prefisso, ultimo comando e sua forma.],
  [`kill_yank`], [`RwLock<KillYank>`], [Kill ring, ultimo yank, flag «il comando precedente ha ucciso/incollato», ultimo rettangolo ucciso, testo dovuto agli appunti di sistema.],
  [`macros`], [`RwLock<Macros>`], [Macro in registrazione, ultima macro, profondità delle riproduzioni, contatore.],
  [`history`], [`RwLock<History>`], [Storia dei prompt per chiave (100 voci per chiave predefinite).],
  [`visits`], [`RwLock<Visits>`], [File visitati, dal più recente, e dove era il punto in ognuno (@memoria).],
  [`findings`], [`RwLock<Findings>`], [Le segnalazioni dei produttori, per file e per produttore, e i loro marcatori (@segnalazioni).],
  [`log`], [`RwLock<Log>`], [Righe diagnostiche e file a cui sono copiate.],
  [`runtime`], [`RwLock<Runtime>`], [Colonna obiettivo, isearch e sostituzione in corso, `FuelMeter`, pila delle chiamate per i backtrace, tema in uso e tema di fabbrica, i lavori avviati da Lisp per nome.],
  [`echo_message`], [`RwLock<EchoMessage>`], [Testo dell'area messaggi con l'istante in cui è stato scritto.],
  [`pending_keys`], [`RwLock<Vec<KeyEvent>>`], [Tasti di una sequenza non ancora completa.],
  [`owed`], [`RwLock<Vec<`\ `OwedCallback>>`], [Callback chieste dai lavori di sfondo e non ancora eseguite (@callback-dovute).],
  [`idle_timers`], [`Mutex<IdleTimers<B>>`], [Inizio dell'attesa di input e timer ordinati per durata (@callback-dovute).],
  [`current_results`], [`RwLock<Option<String>>`], [Il buffer di risultati che `next-error` percorre.],
  [`grammar_epoch`], [`AtomicU64`], [Quante volte è cambiata una grammatica: il timbro di una colorazione.],
  [`syntax_changed`], [`Topic`], [L'argomento `syntax-changed`, risolto una volta (@argomenti).],
  [`locate`], [`Locate`], [Le risposte delle risalite e le risalite ancora fuori, sotto un `Mutex` suo (@risalita).],
  [`file_index`], [`FileIndex`], [Gli indici delle directory visitate e le visite ancora fuori, sotto un `Mutex` suo (@indice-file).],
  [`work`], [`WorkManager<`\ `EditorState<B>>`], [Il lavoro asincrono: i lavori dell'esecutore e i thread dedicati (@sfondo).],
  [`background_change`], [`BackgroundChange`], [Se un lavoro ha cambiato lo schermo dall'ultima fotografia, e come dirlo al front-end (@utenti-sfondo).],
  [`running`], [`AtomicBool`], [Falso dopo `quit`.],
  [`shell_commands`], [`AtomicUsize`], [Quanti comandi di shell stanno girando.],
  [`command_errors`], [`AtomicUsize`], [Quanti comandi sono falliti: la riproduzione di una macro si ferma al primo.],
)

`EditorState` implementa `Debug` e `PartialEq` solo perché `LispContext` li
richiede, ma tutti e due rispondono invece di andare in panic: `Debug` stampa
i nomi dei buffer, o `<locked>` se la tabella è sotto un lock di scrittura,
perché stampare non deve aspettare; `PartialEq` confronta per identità, e due
handle sono uguali quando condividono lo stato, come ogni clone di uno.

== Le regole dei compartimenti <regole-compartimenti>

Ogni compartimento le segue; la documentazione di `managers/mod.rs` le
riassume.

#ref-table(
  columns: (5.0cm, 1fr),
  header: ([Regola], [Perché]),
  [Un compartimento non raggiunge un altro compartimento.], [Riceve i valori che gli servono e restituisce risposte (`Windows::scroll_focused` riceve un numero di righe, non un buffer). Così solo la facciata tiene due lock insieme.],
  [Non consegna guardie.], [Si accede allo stato solo con una closure (`windows(|w| …)`), e il lock non sopravvive alla domanda.],
  [Non valuta mai.], [Nessun compartimento riceve un `Env`. Può conservare valori Lisp (il corpo di un hook), mai eseguirli: Lisp può rientrare nell'editor da qualunque primitiva.],
  [Risponde con un verdetto, non con un effetto.], [Quando un'operazione ha conseguenze altrove (un buffer da ripuntare, una finestra da rifocalizzare) restituisce un enum come `BufferRemoved` o `WindowRemoved`, e la facciata agisce.],
  [Non fa nulla di lento con il lock preso.], [Niente disco, rete o attese. Registrare una diagnostica aggiunge una riga alla lista e basta: il file lo scrive il watchdog con `Log::flush`, che tiene il lock della lista solo per copiare le righe.],
)

Le prime quattro regole servono alla correttezza: ognuna toglie un modo in
cui due pezzi dello stato si possono vedere in disaccordo. L'ultima serve alla
latenza, ed è quella che si rompe per sbaglio, perché romperla non costa nulla
finché il disco è veloce e l'albero piccolo. Il segnale è un lock tenuto
attraverso una chiamata di cui non si controlla la durata: una lettura o una
scrittura, un'allocazione grande quanto un file, una callback. Se non si sa
dire quanto dura il corpo, si copia fuori ciò che serve e si rilascia prima.

La regola che nasce da tutte queste, e che vale anche fuori dai compartimenti,
è una sola: #emph[mai tenere un lock attraverso una chiamata all'interprete].
`run_hook` copia la lista degli hook e rilascia `modes` prima di valutarli;
`command_specs` restituisce dati posseduti perché `call-interactively` valuta
Lisp subito dopo. Un `RwLock` non è rientrante: un hook che chiama `add-hook`
mentre lo stesso thread tiene il lock di lettura del registro si blocca per
sempre, ogni volta.

== I compartimenti <compartimenti>

Ogni compartimento è un tipo di `managers/`, sotto un `RwLock` della facciata,
e tiene un'invariante che i suoi campi presi uno per uno non terrebbero.

#ref-table(
  columns: (3.2cm, 1fr),
  header: ([Compartimento], [Che cosa garantisce]),
  [`Buffers`], [La tabella non è mai vuota, e `current` nomina sempre un buffer della tabella: `make_current` e `bind_current` rifiutano un nome assente, `rename` e `remove` spostano `current` nello stesso passo.],
  [`Windows`], [Il focus nomina sempre una finestra che esiste nell'albero in vista, e l'ultima finestra affiancata non si chiude; ogni tab nascosta ha il suo albero, e un id nomina una finestra sola in tutto l'editor (@le-tab).],
  [`Tabs`], [La lista non è mai vuota, `selected` nomina una tab della lista, due tab non hanno lo stesso nome e un id non torna (@le-tab).],
  [`Modes`], [Le metà globali e quelle dei modi --- keymap, sorgenti di completamento, hook --- si leggono sotto lo stesso lock, nell'ordine in cui la risoluzione le consulta.],
  [`Commands`], [L'argomento prefisso appartiene a un comando solo, e i comandi in attesa di argomenti si chiudono in ordine inverso a quello in cui sono cominciati.],
  [`KillYank`], [I flag «il comando precedente ha ucciso, ha incollato» valgono rispetto all'anello e si spostano insieme, una volta per comando.],
  [`Macros`], [I tasti di una registrazione diventano l'ultima macro in un passo solo, e nessun tasto riprodotto viene registrato, a qualunque profondità.],
  [`History`], [Un cammino nella storia vale solo nell'anello e nel prompt in cui è cominciato.],
  [`Visits`], [Un percorso compare al più una volta in ogni lista, i file recenti e le posizioni, e ogni lista va dal più recente e resta entro il suo limite.],
  [`Connections`], [Un prefisso, com'è scritto (`/ssh:dev:`), ha al più una connessione; quella che ne sostituisce un'altra esce dal compartimento e si chiude fuori dal lock, perché chiuderla ne uccide il programma (@smistamento).],
  [`KeptValues`], [Un nome ha al più un valore, tenuto come il testo che `prin1-to-string` ne scrive: ciò che vi entra si rilegge.],
  [`Findings`], [Una coppia di produttore e file ha al più un insieme di segnalazioni, che una sostituzione cambia in un passo; un insieme sostituito non riceve i marcatori fatti per lui (@segnalazioni).],
  [`Log`], [Ogni riga arriva al file una volta e nell'ordine in cui è stata registrata, salvo le scritture che falliscono e le righe uscite dalla lista prima di essere scritte.],
  [`Runtime`], [Nessuna: raggruppa ciò che appartiene alla sessione e non a un documento (@decisioni-stato).],
  [`Menus`], [Due voci di uno stesso menu non hanno la stessa etichetta, e un'etichetta che è di un sottomenu non diventa una voce, né il contrario; l'id di una voce vale solo per l'ultimo menu risolto del suo genere (@menu).],
  [`Loader`], [Una feature fallita non è mai in vigore, e ciò che è stato fornito durante un `require` fallito se ne va con lui; le funzioni in attesa di una feature si consegnano una volta sola, quando arriva (@moduli-lisp).],
)

La facciata raggiunge un compartimento con una #emph[porta] che esegue una
closure: `windows(|w| …)` per leggere, `windows_mut(|w| …)` per cambiare. Il
lock non sopravvive alla domanda, e dentro la closure non si richiama la
facciata: un `RwLock` non promette che una seconda lettura sullo stesso thread
riesca; si può chiamare ciò che non prende lock, come fa `set_mode`, che sposta
il contatore delle grammatiche dentro la porta di `modes`. `Log` è il solo che
prende il lock da sé: `Log::append` e `Log::flush` ricevono il `RwLock<Log>`,
perché il WorkManager registra senza tenere un editor, che lo contiene.

== Le coppie con `editor/` <coppie>

`managers/` ed `editor/` si accoppiano per nome, con una regola sola.

- `managers/X` è il compartimento: i campi sotto un lock e le operazioni che
  non hanno bisogno d'altro.
- `editor/X` è la sua metà della facciata: i metodi di `EditorState` che danno
  alle operazioni di X un nome da editor (`command_specs` per
  `Commands::specs`, perché la facciata ha anche nomi di buffer e di finestre) e
  ciò che usa X insieme a un altro compartimento, al testo di un buffer o
  all'interprete.
- Le porte dei lock stanno tutte in `editor/mod.rs`, accanto ai campi: è il
  solo file che prende i lock dei compartimenti. Una porta sola ne tiene due,
  `windows_mut_with_buffers`, per `snapshot`, che compone ogni finestra sul
  buffer che mostra (@ordine-lock).
- Un metodo che inoltra una chiamata sola al compartimento X sta in
  `editor/X.rs`, chiunque lo chiami: i cinque del tema in `runtime.rs`, quelli
  che il mouse chiede alle finestre in `windows.rs`.
- Un compartimento senza metodi di facciata non ha un file in `editor/`: oggi
  `history`, le cui porte bastano.
- `editor/tabs.rs` tiene solo ciò che cambia le tab e le finestre insieme:
  creare, scegliere e chiudere una tab. I nomi, l'ordine e i dati, che
  toccano `Tabs` soltanto, le primitive li chiedono alla porta (@le-tab).
- Chi ha bisogno di un compartimento solo, primitive comprese, usa la porta:
  `ctx.modes(|m| …)` in una primitiva è previsto.

Gli altri file di `editor/` portano il nome di ciò che coordinano --- `keys.rs`,
`mouse.rs`, `frame.rs`, `boot.rs`, `settings.rs`, `replace.rs`, `results.rs`,
`background.rs`, `session.rs` --- e tengono solo ciò che mette insieme più cose: un
compartimento e il testo di un buffer, l'interprete o un altro compartimento.
`work.rs` è la facciata del WorkManager, che non è un compartimento: lo si
raggiunge intero (`work()`), perché non ha un lock che si possa prendere fuori
ordine o tenere attraverso l'interprete. L'implementazione di `LispContext`,
il contratto dell'editor con l'interprete, sta in `mod.rs`.

== L'ordine dei lock <ordine-lock>

Quando un'operazione deve tenere più lock insieme, li prende in quest'ordine.
Sono due a farlo. `snapshot` tiene `windows`, in scrittura, `buffers` e i
buffer che compone, attraverso la sola porta che apre due compartimenti,
`windows_mut_with_buffers`. La risoluzione di un tasto tiene `pending_keys`
mentre legge il buffer corrente e poi interroga `modes`, e lo prende in
scrittura per togliere una mappa `Release`. Ogni altro percorso copia fuori ciò
che gli serve e rilascia prima di prendere il lock seguente; `echo_message` e
gli altri compartimenti si prendono da soli. `findings` è una foglia per
costruzione: le sue operazioni che toccano un buffer lo rilasciano prima di
bloccarlo, e riconoscono con una generazione ciò che è cambiato nel frattempo
(@segnalazioni). Anche `snapshot` lo prende da solo, prima di `windows`, per
copiarne fuori ciò che il fotogramma disegna (@segnalazioni-schermo). Sono
foglie anche la tabella dei processi dialoganti e i lock di ogni loro
`Exchange` --- la coda, l'ingresso, lo stato ---: nessuno si tiene mentre se ne
prende un altro o mentre gira il Lisp (@processi-dialoganti). E lo è `menus`:
la risoluzione di un menu ne copia fuori le voci e lo rilascia prima di
valutarne le condizioni (@menu). Anche `connections` è una foglia: `host_of`
ne clona l'`Arc` della connessione e lo rilascia prima di ogni richiesta, e
nessun lock di una connessione si prende mentre lo si tiene. E lo è `tabs`:
il cambio di tab prende `windows` e poi `tabs`, uno alla volta, e i dati di
una tab escono copiati (@le-tab). Sono foglie anche la tabella dei terminali
e il lock del `Terminal` di ognuno: il thread che legge lo tiene per un pezzo
di output, un comando per prenderne gli eventi o leggerne i modi, `snapshot`
per leggere le righe che una finestra mostra, sotto `windows` e `buffers` ma
dopo aver lasciato il buffer, e nessuno prende altro mentre lo tiene
(@term-editor, @term-disegno). Il pty e il frame trattenuto di una `Console`
hanno un lock ciascuno, anch'esso una foglia. E lo è `capabilities`, ciò che
il front-end sa disegnare: si copia e si rilascia (@capacita).

#canvas(height: 3.4cm)[
  #node(1.4cm, 1.0cm, 2.4cm, 0.8cm, [ambiente Lisp\ (`Env`)], fill: paper)
  #node(5.0cm, 1.0cm, 2.8cm, 0.8cm, [`pending_keys`])
  #node(8.6cm, 1.0cm, 2.4cm, 0.8cm, [`windows`])
  #node(11.8cm, 1.0cm, 2.2cm, 0.8cm, [`buffers`])
  #node(15.0cm, 1.0cm, 1.9cm, 0.8cm, [un `Buffer`])
  #carrow((2.6cm, 1.0cm), (3.6cm, 1.0cm))
  #carrow((6.4cm, 1.0cm), (7.4cm, 1.0cm))
  #carrow((9.8cm, 1.0cm), (10.7cm, 1.0cm))
  #carrow((12.9cm, 1.0cm), (14.05cm, 1.0cm))
  #node(15.0cm, 2.6cm, 1.9cm, 0.7cm, [`modes`])
  #carrow((15.0cm, 1.4cm), (15.0cm, 2.25cm))
  #note(0.2cm, 2.15cm)[le variabili si leggono #emph[prima] di ogni altro lock e mai con uno preso: `snapshot` legge le impostazioni,\ poi le segnalazioni, poi l'area messaggi, poi `windows` e `buffers` insieme; la risoluzione di un tasto tiene `pending_keys`,\ legge il modo del buffer corrente e solo dopo prende `modes`.]
]

`buffers` ha una particolarità: nel percorso comune non viene tenuto mentre si
blocca un buffer. `with_buffer` e `with_current_buffer` clonano l'`Arc` del
buffer dalla tabella, #emph[rilasciano] la tabella e solo allora bloccano il
buffer. Così chi scrive in un buffer non chiude fuori dalla tabella gli altri
thread --- l'evidenziatore e lo scanner la percorrono mentre l'utente scrive.
Soltanto `snapshot` tiene la tabella e i singoli buffer insieme, nell'ordine
indicato.

== Accesso ai buffer

#canvas(height: 3.6cm)[
  #node(2.4cm, 0.6cm, 4.4cm, 0.8cm, [`with_current_buffer_mut(f)`])
  #carrow((4.6cm, 0.6cm), (6.4cm, 0.6cm))
  #node(9.1cm, 0.6cm, 5.2cm, 0.8cm, [`buffers(|b| b.current_handle())`\ lock della tabella, clona l'`Arc`], fill: paper)
  #carrow((11.7cm, 0.6cm), (12.6cm, 0.6cm))
  #node(14.3cm, 0.6cm, 3.2cm, 0.8cm, [tabella rilasciata])
  #carrow((14.3cm, 1.0cm), (14.3cm, 1.75cm))
  #node(12.6cm, 2.2cm, 6.6cm, 0.8cm, [`handle.write()` → `f(&mut Buffer)` → rilascio])
  #note(0.2cm, 1.7cm)[`with_buffer(nome, f)` fa lo stesso per nome,\ e risponde `None` se il buffer non esiste;\ il buffer corrente esiste sempre.]
]

`Buffers` non è mai vuoto: nasce con `*scratch*` corrente. Le funzioni che
cambiano quale buffer è corrente passano tutte da `make_current` o, per
`set-buffer`, che agisce su un buffer senza mostrarlo, da `bind_current`, che
non tocca l'ordine dei buffer recenti: tutte e due rifiutano un nome assente
dalla tabella (@decisioni-stato).

== L'editor come contesto dell'interprete

`EditorState<B>` è il `T: LispContext` dell'interprete:

#ref-table(
  columns: (5.4cm, 1fr),
  header: ([Metodo del trait], [Implementazione]),
  [`consume_fuel(n)`], [`FuelMeter` di `Runtime` (clonato fuori dal lock); `Exhausted` diventa `OutOfFuel`.],
  [`log_diagnostic(msg)`], [`Log::append`: la riga va nella lista; il file lo scrive il watchdog (`Log::flush`).],
  [`with_unwind(cleanup)`], [Esegue la pulizia di un `unwind-protect` con il carburante che resta e, finito quello, con una riserva di 100.000 passi, che non passa alla valutazione ordinaria e non si ricarica fino al prossimo scope esterno.],
  [`begin_thread_evaluation()`], [`arm_thread()`: il nuovo thread riceve il budget configurato.],
  [`push_call_frame` / `pop_call_frame` / `call_frame_depth` / `truncate_call_frames`], [La pila `call_stack: Vec<String>` di `Runtime`, che `report_error` legge come backtrace.],
)

Lo scope di carburante dell'editor è `begin_command()`: lo aprono
`run_command_form`, ogni funzione di un hook (anche di
`window-size-change-functions`), `report_error`, ogni callback dovuta ed
`eval_file`. Solo l'apertura più esterna
ricarica il budget (10.000.000 di passi), quindi un `eval-file` dentro un
comando consuma il budget del comando, e così `pre-command-hook`, che gira
dentro lo scope del comando. `post-self-insert-hook` e `post-command-hook`,
invece, girano dopo che lo scope si è chiuso: ogni loro funzione riparte con il
budget pieno.

== Le decisioni <decisioni-stato>

+ *Lo stato è diviso in compartimenti, ognuno sotto un lock.* Un compartimento
  raccoglie i campi che sono un fatto in più pezzi. Sotto lock separati si
  vedrebbero a metà di un cambiamento --- il focus che nomina una finestra che
  il layout ha già tolto --- e ogni operazione che ne tocca due dovrebbe
  prenderli in un ordine scritto altrove. Sotto un lock solo non c'è un ordine
  da rispettare, e il disaccordo non si può vedere.
+ *`current` non nomina mai un buffer assente.* Nella tabella, `current` è una
  chiave e `recency` una lista di chiavi: due pezzi su tre valgono solo
  rispetto al terzo. `current` si cambia solo con `make_current` e
  `bind_current`, che rifiutano un nome assente, e `rename` e `remove` lo
  spostano nello stesso passo, non lasciandolo al chiamante. Un nome assente
  diventato corrente farebbe fallire la ricerca successiva con un panic, e con
  l'editor andrebbe perso ciò che non era salvato nelle altre finestre.
+ *`Buffers` non legge il testo e non conosce le finestre.* Ciò che un buffer
  contiene è di `Buffer`, e chi lo mostra sono le finestre, che ne tengono il
  nome. Il rapporto è a senso unico, e i due compartimenti non hanno bisogno
  l'uno del lock dell'altro: quando un nome cambia o un buffer sparisce,
  `BufferRenamed` e `BufferRemoved` lo dicono e la facciata ripunta le finestre.
  `rename` non tocca neppure il campo `name` del buffer: bloccare un buffer
  tenendo la tabella metterebbe la tabella in coda a chi sta scrivendo nel
  buffer.
+ *I campi di `Commands` sono la vita di un comando.* Il registro dice che cosa
  può eseguire `M-x` e con quali argomenti, l'argomento prefisso è il conteggio
  scritto prima, la pila è ciò che resta da raccogliere, gli ultimi due campi
  sono ciò che resta al comando successivo. Si scrivono tutti nel corso di un
  tasto, e l'ordine in cui lo sono è il protocollo. Che il prefisso sia ancora
  in lettura è un campo a sé: «nessun argomento» e «un argomento finito» sono
  stati diversi, e una cifra significa cose diverse nei due.
+ *Gli hook stanno con i modi, non con i comandi.* Sembrano macchinario dei
  comandi, ma un hook appartiene a un modo: quelli registrati per tutti i modi
  sono la metà globale di `MajorMode::hooks`, come la keymap globale lo è di
  `MajorMode::keymaps`.
+ *Guardare indietro nella storia non fa perdere ciò che si scriveva.* Il primo
  passo indietro mette da parte il testo del prompt, e andare avanti oltre la
  voce più recente lo restituisce. Altrimenti, per tornare a ciò che si stava
  scrivendo, bisognerebbe annullare il prompt e ricominciare.
+ *La storia non ricorda tutto.* Non ricorda la stringa vuota, che è come si
  esce da un prompt, né la ripetizione della voce più recente: lo stesso
  comando eseguito quattro volte lascia una voce, o tornare indietro di un
  passo costerebbe quattro tasti. Una ripetizione più vecchia resta dov'è e si
  aggiunge di nuovo in testa: spostarla riordinerebbe la storia sotto l'utente.
  Il tetto, cento voci come in Emacs, è per prompt, così un prompt usato di
  continuo non spinge fuori le voci di un altro. Ai due capi di un anello il
  prompt resta com'è, invece di ricevere una copia di sé: il tasto deve poter
  dire «sei alla fine».
+ *Anello e flag di `KillYank` stanno insieme.* L'anello da solo sarebbe un
  campo. Ne fanno un compartimento le due domande che Emacs fa a ogni kill e a
  ogni yank: il comando precedente ha ucciso? ha incollato? Una serie di `C-k`
  deve fare una voce sola, e `yank-pop` deve sapere quale testo ha appena
  inserito uno yank. Sotto lo stesso lock «accodare o aggiungere» e «flag ed
  estensione dello yank» sono ciascuno un'operazione sola.
+ *Due flag per domanda.* Un comando alza `killed_this` mentre gira, e
  `roll_over` lo sposta in `killed_last` quando è finito; lo stesso per lo
  yank. Con un flag solo, un comando non potrebbe chiedere che cosa ha fatto il
  precedente senza vedere anche ciò che ha appena fatto lui. Le due coppie si
  spostano insieme, perché un comando chiede di tutte e due.
+ *Il rettangolo ucciso non sta nell'anello.* Un rettangolo è una forma, e
  l'anello contiene testo: con un rettangolo nell'anello ogni yank dovrebbe
  chiedersi che forma ha, e un blocco copiato da un terminale non si
  distinguerebbe dalle righe di cui è fatto. È un posto e non un anello suo,
  perché non c'è uno `yank-pop` dei rettangoli; e due kill di rettangolo di
  seguito sono due rettangoli, non un blocco che sullo schermo non c'è mai
  stato.
+ *La lista del log e il suo file sono una cosa sola.* Il file è lo specchio
  della lista: abilitarlo scrive tutto ciò che è stato registrato fino a quel
  momento, così il file contiene la storia intera e non solo ciò che è venuto
  dopo. Funziona solo se lista e file si sistemano insieme, sotto lo stesso
  lock: altrimenti una riga registrata in mezzo da un altro thread arriverebbe
  troppo tardi per la storia e troppo presto per il file.
+ *Il file del log non lo scrive chi registra.* Registrare aggiunge una riga e
  la conta come non scritta, e basta: niente disco, quindi registrare costa lo
  stesso con il disco pieno o con la directory di casa in rete, e nessun
  comando, nessun passo dello scheduler aspetta una scrittura. Scrive
  `Log::flush`, che il watchdog chiama a ogni giro, un quarto di secondo per
  impostazione: su un thread che non è bloccato quando il resto lo è, che è
  quando un log serve. Un'ultima volta alla chiusura.
+ *`Log` prende il suo lock da sé e non va mai in panic.* È il solo
  compartimento con funzioni che ricevono il proprio `RwLock`, perché il
  WorkManager registra senza tenere un editor (@sfondo). Una scrittura che
  fallisce si perde, lasciando un buco nel file, e un lock avvelenato si usa
  così com'è: `flush` gira sul watchdog, che riporta i panic degli altri e non
  deve averne di suoi --- con il disco pieno, salvare un file registra una
  diagnostica la cui scrittura fallisce a sua volta.
+ *Una macro registra tasti, non comandi.* Non ogni tasto diventa un comando:
  `C-u` e le cifre li prende il lettore dell'argomento prefisso, e
  `zap-to-char` legge il suo carattere con una cattura di tasti, senza un
  secondo comando. Un registratore che guardasse i comandi riprodurrebbe
  `zap-to-char` come l'attesa di un carattere che non arriva. I tasti seguono
  poi ciò che significano #emph[ora]: si cambia un legame e la macro fa la cosa
  nuova, come in Emacs. E si scrivono gratis: `describe_keys` e
  `parse_key_sequence` sono inversi, quindi una macro è una stringa nella
  sintassi di `define-key`.
+ *Registrazione e riproduzione stanno insieme.* Finire una registrazione
  sposta i tasti nel posto dell'ultima macro: separati, un lettore in mezzo
  vedrebbe due copie o nessuna. E se un tasto si registri è una domanda su
  registrazione e riproduzione insieme: una macro che ne chiama un'altra
  registra la chiamata, non ciò in cui si espande. I comandi del registratore
  (`NOT_RECORDED`) non si registrano, perché i tasti che chiudono una
  registrazione si premono mentre gira: l'elenco è per nome e sta accanto allo
  stato, perché quali comandi siano del registratore è una domanda sua.
+ *Le riproduzioni annidate hanno un tetto.* Una riproduzione è una chiamata
  Rust attraverso il gestore dei tasti, quindi una macro che chiama se stessa
  fa crescere la pila, che finisce molto prima del carburante --- se ne
  spendono pochi passi per livello --- e una pila finita chiude il processo
  invece di dare un errore. Sedici livelli bastano: l'annidamento legittimo,
  una macro che chiama una macro con nome che ne chiama un'altra, ne usa due o
  tre.
+ *Le metà globali stanno con il registro dei modi.* La keymap di un modo e
  quella globale si consultano in quest'ordine a ogni tasto, e le sorgenti di
  completamento del modo e quelle globali si fondono a ogni completamento.
  Separate, chi le legge dovrebbe sapere che i posti sono due e prenderli
  nell'ordine giusto. La keymap transitoria e i tasti di ripetizione stanno
  sotto lo stesso lock, così risolvere un tasto prende un lock solo.
+ *Gli hook e le sorgenti si copiano fuori prima di chiamarli.* Le liste di
  `Modes` contengono espressioni Lisp, e niente in `Modes` le chiama: ogni
  lettura le copia e rilascia il lock. Un hook che chiama `add-hook`,
  `define-key`, `make-mode` o `add-syntax-rule` vuole questo lock in scrittura,
  e con il lock tenuto si bloccherebbe ogni volta, su un thread solo, con un
  Lisp qualunque.
+ *Il cammino tra le keymap si scrive una volta.* `binding_for`, `is_prefix` e
  `bindings` rispondono sui legami in effetto accanto alla risoluzione che
  l'editor esegue, e ne condividono il cammino. Un secondo cammino scritto
  altrove sarebbe una seconda risposta a «che cosa fa questo tasto», e le due
  divergerebbero la prima volta che l'ordine cambiasse. Ogni legame porta con
  sé la mappa da cui viene (`BindingSource`): «`g` esegue `dired-refresh` qui,
  perché il buffer è in `dired-mode`» è quasi tutto ciò che vuole sapere chi
  cerca un tasto.
+ *I modi per nome di file sono una lista ordinata.* I modelli si
  sovrappongono --- `\.rs$` e `^Cargo\.` corrispondono entrambi a `Cargo.rs`
  --- e quale vince deve averlo deciso qualcuno, non un hash: vince il primo
  dichiarato.
+ *I tasti di ripetizione si dichiarano.* La regola che verrebbe in mente,
  «dopo una sequenza che finisce con K, un K da solo ripete», farebbe di `f`
  dopo `C-x C-f` un altro `find-file`.
+ *`Runtime` raggruppa per durata, non per un'invariante.* Gli altri
  compartimenti tengono insieme un fatto in più pezzi; questi campi no: nessuna
  operazione ne tocca due, e metterli insieme non chiude nessuna finestra di
  disaccordo. Il guadagno è più piccolo: la facciata non porta otto lock
  indipendenti, e chi cerca lo stato dell'editor, distinto da quello di un
  documento, ha un posto solo. Il tema sta qui in mancanza di meglio: è
  dell'interfaccia, e si sposterà quando ci sarà un compartimento suo.
+ *Il carburante non sta sotto il lock di `Runtime`.* `FuelMeter` si
  sincronizza da sé: il budget vivo è una variabile del thread, e l'atomico
  dietro si legge solo quando si apre uno scope. Si tiene come `Arc` e si dà
  per clone, così chi apre uno scope, che dura un comando intero, non tiene il
  lock attraverso l'interprete.
+ *Le finestre non leggono i buffer.* Una finestra nomina un buffer e non sa
  altro. Dove un'operazione ha bisogno di qualcosa del buffer --- lo
  scorrimento il numero di righe, `C-l` la riga del punto --- riceve il numero:
  i due compartimenti non si tengono mai insieme, e le operazioni si provano
  senza un editor. Per lo stesso motivo un clic risponde con una colonna dello
  schermo, che `editor/mouse.rs` traduce in una colonna del buffer: una riga
  con testo virtuale è più larga della sua riga di testo.
+ *I doppi clic li conta l'editor.* Un terminale manda una pressione per volta
  e nient'altro: «questa è la seconda nello stesso punto» lo sa solo chi tiene
  la prima, e deve essere l'editor, perché in un front-end sarebbe un calcolo
  da rifare in ogni front-end. Due clic sono una coppia nella stessa cella
  entro 400 ms, un po' meno del `double-click-time` di Emacs. La stessa cella e
  non una vicina, perché un clic subito accanto al precedente sposta il cursore
  di un carattere, e leggerlo come doppio sarebbe l'errore più fastidioso. Dopo
  una coppia il primo clic si dimentica: tre pressioni sono una coppia e una
  singola.
+ *Un trascinamento si ricorda, e scorre a tempo.* È l'unico gesto del mouse
  che non è un evento solo: dove è cominciato decide che cosa significano gli
  eventi dopo, ovunque sia andato il puntatore. Un puntatore fermo fuori dalla
  finestra non manda eventi, ma la selezione deve continuare: per questo lo
  scorrimento durante il trascinamento è un timer di 60 ms, non una risposta
  al movimento.
+ *Una striscia divide il frame e non prende il focus.* `open_bottom` apre una
  finestra alta esattamente quanto chiesto sotto tutte le altre, che cedono
  ciascuna una parte dello spazio: una striscia è del frame, non di una
  finestra tagliata a metà. Il focus resta dov'è, perché la striscia si mostra
  mentre si scrive altrove --- i completamenti sotto un prompt --- e il focus
  che si spostasse renderebbe corrente il suo buffer: il tasto successivo
  finirebbe nella lista dei suggerimenti.
+ *I float sono nel giro delle finestre, ma non nel loro conto.* `all_ids`
  mette i float dopo le finestre affiancate, dal più vecchio, perché un float
  da cui il focus è uscito sarebbe altrimenti irraggiungibile. `count` conta
  solo le affiancate, perché decide se una finestra si può chiudere e che cosa
  annulla `C-x 1`, e un prompt disegnato sopra non divide nulla.
+ *Scorrere sposta la vista, e il punto la segue.* `C-v` sposta la vista e il
  punto la segue solo se ne è uscito, come in Emacs: spostare il punto e
  lasciare che il disegno lo insegua lo porterebbe al bordo invece di
  tenergli il posto sullo schermo. Due righe restano in comune tra una
  schermata e l'altra. La rotella segue la stessa regola nella finestra con il
  focus, e nelle altre lascia il punto dov'è: il punto è del buffer, e
  un'altra finestra può mostrare lo stesso buffer. La rotella porta l'ultima
  riga fino in cima, `C-v` solo fino in fondo: la prima guarda la fine di un
  file, il secondo lo legge.
+ *La facciata dà ai compartimenti nomi da editor.* `is_command` inoltra a
  `Commands::is_command`, e sembra un doppione; ma per lo più rinomina:
  `Commands::specs` è chiaro perché il tipo dice di che cosa parla, mentre
  `EditorState`, che ha anche nomi di buffer e id di finestre, ha bisogno di
  `command_specs`. Togliere gli inoltri metterebbe in ogni chiamata quale
  compartimento tiene che cosa, e spostare un campo tra due compartimenti
  cambierebbe ogni chiamante invece di un inoltro.
+ *Un inoltro sta con il suo compartimento.* Chi cerca che cosa l'editor
  offre su un compartimento lo trova in un file, e chi scrive un inoltro nuovo
  sa dove metterlo, chiunque sia a usarlo. I file di coordinamento restano
  fatti di coordinamento.
+ *Una porta sola tiene due compartimenti.* `snapshot` compone ogni finestra
  contro la tabella dei buffer, e ne sposta lo scorrimento: ha bisogno di
  `windows` in scrittura e di `buffers` insieme. La porta che li apre
  entrambi li prende nell'ordine dei lock, scritto così in un posto solo
  (@ordine-lock).
+ *Il contatore delle grammatiche sta accanto al registro, non dentro.* Una
  colorazione porta il timbro della grammatica sotto cui è stata calcolata, e
  aggiungere una regola non cambia il testo: senza il contatore nessuno se ne
  accorgerebbe. Ogni fotografia chiede a ogni buffer se la sua colorazione è
  indietro, e un atomico fuori dal registro risponde senza prenderne il lock.
  Si sposta solo sotto il lock in scrittura del registro, dopo il cambio della
  grammatica, e lo si legge sotto quel lock insieme alla grammatica: le due
  cose non si vedono mai in disaccordo. Una tabella sintattica che cambia
  emette `syntax-changed` e non sposta il contatore: è dell'altro lessico.
+ *Il messaggio e il suo istante stanno sotto un lock solo.* Con due lock, chi
  legge potrebbe accoppiare un messaggio nuovo all'istante del vecchio e
  nasconderlo appena scritto. Ogni messaggio fa ripartire il suo tempo, e un
  messaggio scaduto resta nello stato: è la vista che lo dimentica.
+ *Le callback dovute non sono un compartimento.* Ogni compartimento non sa
  nulla del Lisp, e quella lista ne è fatta: metterla dietro un compartimento
  romperebbe la regola, o chiederebbe una seconda rappresentazione di una
  chiamata, inventata per non dire che cos'è. Sta accanto a `current_results`,
  come stato che la facciata tiene da sé.
+ *Finestra con il focus e buffer corrente cambiano insieme.* Lo fanno in due
  modi soli: `show_in_focused_window` cambia il buffer e lascia il focus,
  `set_focused_window_id` sposta il focus e rende corrente ciò che la finestra
  mostra, e ogni spostamento del focus finisce in `follow_focus`, anche quando
  è il compartimento a spostarlo. Se i due andassero alla deriva, l'editor
  disegnerebbe il cursore in una finestra e scriverebbe in un'altra.
+ *In un buffer in sola lettura si scrive sotto il suo lock.* Una trascrizione
  --- l'uscita di un comando di shell, i risultati di una ricerca --- è in sola
  lettura perché nessuno ci scriva. `append_to_buffer` scrive con
  `Buffer::writable`, che toglie `read-only-mode` e lo rimette dentro un solo
  lock in scrittura: non c'è un momento in cui il buffer è visibile e
  scrivibile. `dired` fa lo stesso dal Lisp, dove non può tenere un
  lock e deve fidarsi che nulla giri in mezzo.
+ *Un file che non c'è si apre vuoto e non modificato.* `new_buffer` con un
  percorso legge il file e fallisce se non può; un file che non esiste non è
  un errore, è il modo comune di crearne uno. `new_file_buffer` fa un buffer
  vuoto che ricorda dove andrà, non modificato: lasciarlo non perde nulla, e
  `C-x C-s` crea il file anche se non si è scritto niente.
+ *Un buffer chiuso con modifiche non salvate lascia la sua copia.* La copia
  del salvataggio automatico si butta quando ciò che teneva è nel file: a un
  salvataggio, e alla chiusura di un buffer senza modifiche. `close_buffer` non
  chiede nulla, e non chiedono `close-buffer` e `kill-buffer-without-saving`
  che lo chiamano: la copia può essere tutto ciò che resta del lavoro.

// ===========================================================================
= Dal tasto al comando <tasto>
// ===========================================================================

== Il vocabolario dei tasti <tasti>

Un `KeyEvent` è un `KeyCode` (`Char(c)`, `Backspace`, `Enter`, `Esc`, `Tab`, le
quattro frecce, `Delete`, `Insert`, `Home`, `End`, `PageUp`, `PageDown`, `F(n)`
per i tasti funzione, e `None`, che nessuno costruisce) più i modificatori
`ctrl`, `alt`, `shift`. Un `MouseEvent` dice che cosa ha fatto il
mouse (`MouseKind`: un pulsante premuto, rilasciato o trascinato, la rotella),
in quale cella del frame e con quali modificatori. Sono i tipi che un
front-end costruisce e consegna a `handle_key_event` e a `handle_mouse_event`.

Nelle associazioni i tasti si scrivono come in Emacs: `C-x`, `M-x`, `C-M-f`,
`S-<tab>`, con i nomi `<ret>`, `<esc>`, `tab`, `<backtab>`, `<backspace>`,
`<space>`, `<left>`, `<right>`, `<up>`, `<down>`, e quelli di Emacs per gli
altri: `<delete>`, `<insert>`, `<home>`, `<end>`, `<prior>` e `<next>` per le
pagine (accettati anche `<pageup>`, `<pagedown>` e `<deletechar>`), da `<f1>` a
`<f35>`. I legami di base li legano come i tasti di Emacs che fanno lo stesso
(`common-keymaps.lisp`), e vim, nello stato normale, come i suoi. I
modificatori `C-`, `M-` e `S-` si leggono in un ciclo, in qualunque ordine e
ognuno una volta: `M-C-x` è `C-M-x`, e `C-C-x` non è un tasto. Con un
carattere `S-` è la sua maiuscola, perché così arriva un carattere con Shift
(`C-S-a` è `C-A`), e con un carattere che non ne ha non è un tasto; con un
tasto con nome, `S-<tab>`, è Shift premuto. `define-key` dà un errore Lisp per
un tasto che non si legge e per un modo che non c'è, invece di rispondere nil
con una riga nel log. Una sequenza è una stringa di tasti separati da spazi:
`"C-x C-f"`. `parse_key_sequence` legge queste stringhe e `describe_keys` le
riscrive nello stesso modo; stanno in `input.rs`, con i tipi.

La keymap globale scritta in Rust (`fill_default_keymaps`) contiene
pochissimo: `M-x` (`command-execute-prompt`), le frecce, e `self-insert` che
inserisce ogni carattere premuto da solo, ASCII o no. Tutto il resto ---
`C-x C-f`, `C-s`, `C-k`, … --- viene da `common-keymaps.lisp` e dagli altri
moduli.

== Le keymap <keymap>

Una `Keymap` associa sequenze di tasti a espressioni Lisp: un nome di comando
(`forward-char`), una forma che porta già i suoi argomenti
(`(self-insert "x")`) o una lambda. Il tipo è `ELispExp`, che
`run_command_form` esegue così com'è; ed è l'unica cosa che `input.rs` prende
da più in alto, perché il suo tipo nomina `EditorState`.

#estratto("input.rs")[
```rust
pub struct Keymap<B: BufferTrait> {
    bindings: HashMap<Vec<KeyEvent>, ELispExp<B>>,  // la sequenza intera
    prefixes: HashSet<Vec<KeyEvent>>,               // ogni prefisso proprio
    character_handler: Option<ELispExp<B>>,         // il ripiego dei caratteri
    key_handler: Option<ELispExp<B>>,               // il ripiego di ogni tasto
}
pub fn insert(&mut self, keys: Vec<KeyEvent>, ast: ELispExp<B>) {
    for len in 1..keys.len() {
        self.prefixes.insert(keys[..len].to_vec());
    }
    self.bindings.insert(keys, ast);
}
```
]

Ogni tasto chiede due cose a una keymap: se la sequenza è un legame (`get`) e
se è l'inizio di uno (`is_prefix`). Tutte e due sono la ricerca in una tabella
hash: `insert` registra i prefissi propri della sequenza insieme al legame, e
`remove` ricostruisce l'insieme dai legami che restano. `binding` aggiunge il
ripiego: un carattere senza modificatori che non è un legame né l'inizio di
uno va al `character_handler`, se c'è; un simbolo diventa `(simbolo "c")`,
ogni altra funzione `(funcall 'f "c")`. `set_character_handler` lo installa,
ed è ciò che fa `(define-key MAPPA "<char>" ...)`; con `nil` lo toglie. Un
secondo ripiego, il `key_handler`, prende ogni altro tasto solo, con o senza
modificatori, che non è un legame né l'inizio di uno, e lo riceve come lo
scrive `describe_keys`: `(term-send-key "C-<up>")`. Per un carattere senza
modificatori il `character_handler`, se c'è, viene prima. Lo installa
`set_key_handler`, e oggi lo ha solo `term-mode` (@term-editor).

Le keymap stanno nel compartimento `Modes`: la globale, quella di ogni modo e
la #emph[transitoria], consultata prima delle altre finché resta installata.
Una `TransientKeymap` è una `Keymap`, il messaggio da mostrare mentre è attiva
e che cosa fare di un tasto che non lega (`OnUnbound`, nella tabella della
risoluzione). La installano le domande a un tasto (`y-or-n`,
`save-some-buffers`), la vista predefinita di `query-replace`, la striscia dei
completamenti e la ripetizione: `TransientKeymap::repeating` costruisce la
mappa `[o]`, che `install_repeat_keymap` rimette dopo ogni comando con un tasto
di ripetizione.

Da Lisp le keymap si cambiano con le primitive di `primitives/keymaps.rs`:
`define-key`, `set-local-keymap`, `set-transient-keymap` e
`clear-transient-keymap`, `define-repeat-key`. Lì sta anche `repeat`, `C-x z`,
che valuta la forma dell'ultimo comando dentro il comando che la ripete: ne
eredita il gruppo di undo e gli hook, invece di aprirne altri dentro i suoi.

=== Le decisioni <decisioni-keymap>

+ *I prefissi si conservano, non si cercano.* Ogni tasto chiede se la sequenza
  è l'inizio di un legame. Rispondere scorrendo i legami vorrebbe dire
  scorrere tutta la mappa, centinaia di voci per i soli caratteri, sul
  percorso tra il tasto e il carattere che compare. L'insieme cambia solo
  quando si definisce un legame, all'avvio o quando l'utente cambia la sua
  configurazione; la domanda si fa a ogni tasto.
+ *Legame e prefissi si registrano insieme.* Un legame senza i suoi prefissi
  sarebbe irraggiungibile: `C-x` da solo risulterebbe non definito, e la
  sequenza verrebbe buttata prima di arrivare a `C-x C-f`. Per questo i campi
  sono privati e `insert` li scrive tutti e due: lo stato sbagliato non si
  può costruire, invece di essere solo sconsigliato. Togliere un legame è
  raro, e `remove` ricostruisce i prefissi invece di contarli.
+ *Domande e offerte sono lo stesso meccanismo.* «Premi `y` o `n`» e «premi
  ancora `o`» sembrano due funzioni diverse, ma sono una keymap consultata per
  prima che poi se ne va: cambia solo `OnUnbound`. Essere una keymap, invece di
  un ciclo che legge le risposte, fa delle risposte comandi normali: si legano
  come tutto il resto, l'aiuto li descrive, e ognuno è un comando a sé per
  l'undo.
+ *Una mappa `Release` non ha un'uscita.* Se ne va dentro la risoluzione del
  tasto, mentre la sequenza è ancora sotto lock, dove non si può chiamare
  l'interprete. Una mappa con una sessione dietro lo dice in `owner`, e la
  sessione si chiude dopo il tasto, fuori dalla risoluzione, quando la sua
  mappa non è più quella in cima (`end_replace_left_behind`): è il caso della
  domanda di `query-replace`, un'offerta che un altro tasto può lasciare.
+ *Un ripiego per ogni tasto, accanto a quello dei caratteri.* Nel
  terminale ogni tasto non legato va al programma, `C-a` e le frecce
  comprese, e il `character_handler` copre solo i caratteri senza
  modificatori. Il secondo ripiego sta nella keymap del modo: i suoi legami e
  i suoi prefissi, come `C-c`, e i modi minori vengono prima, la mappa
  globale dopo. Costo: un campo in ogni keymap, quasi sempre vuoto.
  Scartato: legare in `term-mode` ogni tasto possibile, una mappa enorme che
  non coprirebbe un tasto nuovo.

== `handle_key_event`

#canvas(height: 11.6cm)[
  #node(4.6cm, 0.45cm, 6.4cm, 0.7cm, [`KeyEvent` dal front-end], fill: accent.lighten(85%))
  #carrow((4.6cm, 0.8cm), (4.6cm, 1.2cm))
  #node(4.6cm, 1.6cm, 6.4cm, 0.8cm, [`*key-capture-function*` non nil?])
  #carrow((7.8cm, 1.6cm), (9.6cm, 1.6cm), label: [sì], dy: -7pt)
  #node(12.9cm, 1.6cm, 6.4cm, 0.8cm, [`capture_key_sequence`: stessa risoluzione,\ poi `(funcall WATCHER KEYS TARGET SOURCE)`])
  #carrow((4.6cm, 2.0cm), (4.6cm, 2.45cm))
  #node(4.6cm, 2.85cm, 6.4cm, 0.8cm, [`read_prefix_argument`: `C-u`, cifre, `-`?\ (se la keymap locale non lega `C-u`)])
  #carrow((7.8cm, 2.85cm), (9.6cm, 2.85cm), label: [preso], dy: -7pt)
  #node(12.9cm, 2.85cm, 6.4cm, 0.7cm, [registrato per le macro; fine])
  #carrow((4.6cm, 3.25cm), (4.6cm, 3.7cm))
  #node(4.6cm, 4.15cm, 6.4cm, 0.9cm, [`resolve_key_sequence`:\ transitoria → locale → modo → globale])
  #carrow((7.8cm, 4.15cm), (9.6cm, 4.15cm), label: [prefisso], dy: -7pt)
  #node(12.9cm, 4.15cm, 6.4cm, 0.7cm, [tasti conservati in `pending_keys`;\ un suggerimento sullo schermo la segue; fine])
  #carrow((4.6cm, 4.6cm), (4.6cm, 5.05cm))
  #node(4.6cm, 5.45cm, 6.4cm, 0.8cm, [nessuna associazione?])
  #carrow((7.8cm, 5.45cm), (9.6cm, 5.45cm), label: [sì], dy: -7pt)
  #node(12.9cm, 5.6cm, 6.4cm, 1.3cm, [prefisso valido + tasto di aiuto (`help-key`,\ `C-h`) → `(describe-prefix-keys P)`;\ altrimenti «X is undefined» nell'area messaggi])
  #carrow((4.6cm, 5.85cm), (4.6cm, 6.3cm), label: [no], dx: 10pt)
  #node(4.6cm, 6.75cm, 6.4cm, 0.9cm, [una `Lambda`? senza parametri → `(funcall λ)`;\ con parametri → log e fine])
  #carrow((4.6cm, 7.2cm), (4.6cm, 7.65cm))
  #node(4.6cm, 8.1cm, 6.4cm, 0.9cm, [`run_command_form(ast)`], fill: paper)
  #note(0.2cm, 8.9cm)[I tasti vengono registrati per la macro di tastiera in corso anche quando non eseguono nulla:\ una macro deve riprodurre ciò che è stato premuto, compresi `C-u 5` e i tasti non associati.]
  #note(0.2cm, 9.9cm)[Il front-end chiama `handle_key_event` solo per gli eventi di pressione; l'incolla arriva da\ `handle_paste` come un unico comando `(insert-pasted-text TESTO)`, che passa anch'esso da `run_command_form`.]
]

In codice, la funzione è una sequenza di uscite anticipate:

#estratto("editor/keys.rs")[
```rust
pub fn handle_key_event(&self, event: KeyEvent, env: &Arc<Env<EditorState<B>>>) {
    if let Some(watcher) = env.get_variable(KEY_CAPTURE_FUNCTION) && watcher.is_truthy() {
        self.record_keys(&[event.clone()], None);
        self.capture_key_sequence(event, watcher, env);     // read-key-sequence
        return;
    }
    if !(Commands::is_prefix_argument_key(&event) && self.local_key_claims(&event))
        && self.read_prefix_argument(&event)                // C-u, cifre, -
    {
        self.record_keys(&[event], None);
        return;
    }
    let mut sequence = self.pending_key_events();
    sequence.push(event.clone());
    let mut ast = match self.resolve_key_sequence(event.clone()) {
        Dispatch::Run(ast) => { self.record_keys(&sequence, command_named_by(&ast)); ast }
        Dispatch::Nothing  => return,                       // un prefisso: si aspetta
        Dispatch::Unbound { described, prefix, last } => {
            /* prefisso + tasto di aiuto → describe-prefix-keys; altrimenti
               "X is undefined" nell'area messaggi */
            return;
        }
    };
    if let ELispExp::Lambda(ref lambda) = ast {             // un tasto legato a una lambda
        if !lambda.params.is_empty() { /* log */ return; }
        ast = ELispExp::form(vec![ELispExp::symbol("funcall"), ast]);
    }
    self.run_command_form(ast, env);
}
```
]

== L'argomento prefisso

`C-u` e le cifre non arrivano alle keymap: `Commands::read_prefix_argument` li
prende per primo, a meno che la keymap locale del buffer (`set-local-keymap`)
non leghi `C-u` lei stessa (`local_key_claims`), o che una sequenza sia già
cominciata: dopo `C-c`, `C-u` è il secondo tasto di `C-c C-u`, come in Emacs. Lo stato è la coppia
`prefix_arg: Option<PrefixArg>` e `reading_prefix: bool`.

#canvas(height: 3.7cm)[
  #node(1.5cm, 1.7cm, 2.4cm, 0.8cm, [nessuno], fill: paper)
  #node(5.8cm, 1.7cm, 2.8cm, 0.8cm, [`Raw(n)`: 4#super[n]])
  #node(10.8cm, 0.5cm, 3.0cm, 0.7cm, [`Negative`: −1])
  #node(10.8cm, 2.9cm, 3.0cm, 0.7cm, [`Number(k)`])
  #carrow((2.7cm, 1.7cm), (4.4cm, 1.7cm), label: [`C-u`], dy: -7pt)
  #note(4.75cm, 0.85cm)[`C-u` di nuovo: n+1]
  #carrow((7.2cm, 1.5cm), (9.3cm, 0.65cm), label: [`-`], dy: -7pt)
  #carrow((7.2cm, 1.9cm), (9.3cm, 2.75cm), label: [cifra], dy: 8pt)
  #carrow((10.8cm, 0.85cm), (10.8cm, 2.55cm), label: [cifra], dx: 14pt)
  #note(12.45cm, 2.8cm)[cifra: k·10 ± c]
  #note(12.6cm, 1.35cm)[da ogni stato, un altro tasto:\ il comando parte con l'argomento]
]

Un tasto qualunque che non fa parte dell'argomento chiude la lettura
(`reading_prefix = false`) ma lascia l'argomento al comando che segue. Il
comando lo legge tramite `call-interactively` (le specifiche `p` e `P`); dopo
#emph[ogni] comando, riuscito o fallito, `clear_prefix_argument` lo cancella.
Non esistono le forme `M-4` o `C-4` di Emacs. Mentre l'argomento e la sequenza
sono a metà, `pending_input()` li descrive (`C-u 4 C-x-`) e la TUI li mostra a
destra nella riga dei messaggi.

I caratteri sono legati a forme che portano già il loro argomento,
`(self-insert "x")`; una forma così non passa da `call-interactively`, e
`run_command_form` le aggiunge l'argomento prefisso come conteggio:
`(self-insert "x" 3)`, e `C-u 3 x` inserisce tre «x», in una sola modifica. Solo
alla forma che un tasto esegue: un `self-insert` chiamato da un altro comando
non è moltiplicato da un conteggio dato a quel comando. Un conteggio negativo
è un errore, come in Emacs.

== La risoluzione: `resolve_key_sequence`

Il tasto si aggiunge a `pending_keys`; poi, con un solo lock di lettura su
`modes`, la sequenza viene cercata nelle keymap, in ordine:

+ la #emph[keymap transitoria], se installata;
+ la keymap locale del buffer corrente, se `set-local-keymap` gliene ha data
  una;
+ le keymap dei modi minori accesi nel buffer, dall'ultimo acceso
  (@modi-minori);
+ la keymap del modo maggiore del buffer corrente;
+ la keymap globale.

#estratto("editor/keys.rs")[
```rust
let mut pending = self.pending_keys.write().unwrap();
pending.push(event);
let names = self.keymap_modes();     // la locale, se c'è, i minori, il modo
let current_modes: Vec<&str> = names.iter().map(String::as_ref).collect();
let bound = self.modes(|modes| {
    if let Some(map) = modes.transient() {
        match (
            map.keymap.get(&pending).cloned(),
            map.keymap.is_prefix(&pending),
            map.on_unbound,
        ) {
            (Some(ast), _, _) => return Bound::Command(ast),
            (None, true, _)   => return Bound::Prefix,
            (None, false, OnUnbound::Refuse)  => return Bound::Refused,
            (None, false, OnUnbound::Pass)    => {}
            (None, false, OnUnbound::Release) => release_transient = true,
        }
    }
    // la locale, poi i modi minori, poi il modo, poi la globale
    let hit = modes.binding_below_transient(&current_modes, &pending);
    let prefix = modes.is_prefix_below_transient(&current_modes, &pending);
    match (hit, prefix) {
        (Some(binding), _) => Bound::Command(binding.target),
        (None, true)  => Bound::Prefix,
        (None, false) => Bound::Unbound,
    }
});
if !matches!(bound, Bound::Prefix) { pending.clear(); }
```
]

Una sequenza è cercata #emph[intera]: `pending_keys` contiene già i tasti
precedenti, e la tabella di una keymap associa sequenze di tasti, non tasti
singoli. Un risultato `Prefix` lascia la sequenza in `pending_keys`, in attesa
del tasto successivo; ogni altro risultato la svuota. Un modo che lega un
prefisso tiene viva la sequenza anche se solo la globale la
completa. Le stesse due funzioni (`binding_below_transient`,
`is_prefix_below_transient`) rispondono anche a `key-binding` e ai comandi di
aiuto, così ciò che l'aiuto riporta e ciò che l'editor esegue non possono
divergere.

La keymap transitoria (`TransientKeymap`) è installata da una primitiva o dal
meccanismo di ripetizione e dice che cosa fare di un tasto che non conosce:

#ref-table(
  columns: (2.4cm, 1fr, 1fr),
  header: ([`OnUnbound`], [Comportamento], [Uso tipico]),
  [`Refuse`], [Il tasto è rifiutato in silenzio; la mappa resta. Il messaggio della mappa occupa la riga dei messaggi.], [Una domanda (`y-or-n`, `save-some-buffers`): si risponde solo con i suoi tasti.],
  [`Pass`], [Il tasto prosegue verso le altre keymap; la mappa resta.], [La striscia dei completamenti: si può continuare a scrivere.],
  [`Release`], [Il tasto prosegue; la mappa viene tolta.], [La ripetizione (`C-x o o o`): un'offerta che si può ignorare. Anche la vista predefinita di `query-replace`, la cui sessione si chiude con lei.],
)

Dopo ogni comando, `install_repeat_keymap` controlla se il comando ha un
#emph[tasto di ripetizione] dichiarato (`define-repeat-key`) e in tal caso
installa una mappa `Release` che lo associa al comando stesso.

== `run_command_form`: l'esecuzione di un comando <esecuzione>

Tutto ciò che il tasto, l'incolla, il mouse, la cattura e la riproduzione di
macro fanno eseguire passa da qui.

#canvas(height: 10.9cm)[
  #lane(1.5cm, 0cm, 10.8cm, [`run_command_form`], w: 2.9cm)
  #lane(5.3cm, 0cm, 10.8cm, [undo / kill])
  #lane(8.6cm, 0cm, 10.8cm, [`eval`])
  #lane(11.7cm, 0cm, 10.8cm, [`Commands`])
  #lane(14.6cm, 0cm, 10.8cm, [`Modes`])

  #msg(1.5cm, 5.3cm, 1.2cm, [`undo::begin_command(self-insert?)`])
  #msg(1.5cm, 5.3cm, 1.7cm, [`roll_over_command_flags`])
  #seq-note(1.65cm, 1.9cm)[forma senza argomenti `(nome)` o `nome`\ → `(call-interactively "nome")`]
  #msg(1.5cm, 14.6cm, 3.2cm, [`begin_command()`; `hooks_for(modo, "pre-command-hook")`])
  #msg(1.5cm, 8.6cm, 3.7cm, [ogni hook, poi `eval(ast)`, nello stesso scope])
  #msg(8.6cm, 1.5cm, 4.15cm, [`Ok` / `Err`], dash: "dashed")
  #msg(1.5cm, 11.7cm, 4.6cm, [`clear_prefix_argument`])
  #seq-note(1.65cm, 4.8cm)[`Err` → `report_error` → `(report-error TESTO FRAMES DETTAGLIO)`; si prosegue]
  #msg(1.5cm, 14.6cm, 5.8cm, [`hooks_for(modo, "post-self-insert-hook")`])
  #msg(1.5cm, 8.6cm, 6.3cm, [ogni hook, con il suo scope], dash: none)
  #msg(1.5cm, 14.6cm, 6.9cm, [`hooks_for(modo, "post-command-hook")`])
  #msg(1.5cm, 8.6cm, 7.4cm, [ogni hook, con il suo scope])
  #msg(1.5cm, 11.7cm, 8.0cm, [`set_last_form(ast)` (non per `repeat`)])
  #msg(1.5cm, 14.6cm, 8.6cm, [`install_repeat_keymap`])
  #msg(1.5cm, 11.7cm, 9.2cm, [`set_last_command(nome)`])
  #seq-note(1.65cm, 9.5cm)[`post-self-insert-hook` solo se il comando è `self-insert`]
]

#estratto("editor/commands.rs")[
```rust
pub(super) fn run_command_form(&self, mut ast: ELispExp<B>, env: &Arc<Env<EditorState<B>>>) {
    self.clear_echo_message_before(Instant::now());                // il messaggio di prima
    let bound_command = /* Some(nome) se ast è `nome` o `(nome)`, cioè senza argomenti */;
    let this_command  = /* il simbolo in testa, se c'è */;
    undo::begin_command(this_command == Some("self-insert"));     // nuova epoca
    self.roll_over_command_flags();                                // kill ring
    if let Some(name) = bound_command {
        ast = ELispExp::form(vec![
            ELispExp::symbol("call-interactively"), ELispExp::string(name),
        ]);
    }
    let outcome = {
        let _command = self.begin_command();
        let mode = self.with_current_buffer(|buf| buf.current_mode.clone());
        self.run_command_hook(&mode, "pre-command-hook", env);
        eval(&ast, env.clone(), self)
    };
    self.clear_prefix_argument();
    let failed = outcome.is_err();
    if let Err(e) = outcome {
        let command = /* `this-command`, che M-x e il Return di un prompt cambiano */;
        self.report_error(&command, &e, env);                     // e si prosegue
    }
    let mode = self.with_current_buffer(|buf| buf.current_mode.clone());
    if !failed && this_command == Some("self-insert") {
        self.run_hook(&mode, "post-self-insert-hook", env);
    }
    self.run_command_hook(&mode, "post-command-hook", env);  // chi fallisce è tolto
    self.run_window_change_hooks(env);                       // @hook
    if this_command != Some("repeat") { self.commands_mut(|c| c.set_last_form(Some(ast))); }
    self.install_repeat_keymap(this_command);
    self.set_last_command(this_command);
}
```
]

+ #emph[Area messaggi.] Il messaggio scritto prima che il comando cominci si
  cancella (`clear_echo_message_before`), come in Emacs: ciò che un comando
  dice resta fino al comando dopo, e `Zap to char:` se ne va con il
  carattere, che arriva come il comando della cattura (@cattura). Si
  confronta l'istante in cui il messaggio è stato scritto: uno che un lavoro
  scrive mentre il comando comincia resta.
+ #emph[Undo.] `undo::begin_command` assegna al thread una nuova epoca; tutte
  le modifiche del comando finiranno in un solo gruppo (@undo).
+ #emph[Flag del kill ring.] «Il comando precedente ha ucciso» diventa vero o
  falso #emph[prima] che il comando parta, così una serie di `C-k` si accumula
  in una sola voce del kill ring e un comando che fallisce non lascia il flag
  acceso.
+ #emph[Instradamento.] Una forma senza argomenti diventa una chiamata a
  `call-interactively` con il nome del comando, così l'editor raccoglie gli
  argomenti dichiarati. Una
  forma che porta già i suoi argomenti --- `(self-insert "a")` --- resta
  com'è: il percorso della digitazione non paga nulla.
+ #emph[Esecuzione.] `pre-command-hook`, poi `eval`, dentro lo stesso scope di
  carburante: l'hook spende il budget del comando.
+ #emph[Argomento prefisso] cancellato, anche se il comando è fallito.
+ #emph[Errore.] Il comando a cui l'errore si attribuisce è quello di
  `this-command` dopo l'esecuzione: il comando del legame, o quello che M-x o
  il Return di un prompt hanno fatto partire (@comandi), mai il
  `call-interactively` in cui il legame si trasforma né il
  `minibuffer-confirm` del Return. `report_error` incrementa
  `command_errors`, prende la pila delle chiamate come backtrace e la
  svuota, scrive nel log l'errore intero, `Eval Error: nome: Debug
  dell'errore`, con la pila, e chiama la funzione Lisp `report-error` con
  tre argomenti: l'errore detto per chi legge (`error_text` in
  `editor/log.rs`), la pila e l'errore intero. Quella di `debug.lisp` mette
  il primo nell'area messaggi e, se `debug-on-error`, apre una finestra
  `*Backtrace*` con gli altri due. Poi il comando prosegue come uno riuscito,
  tranne che per «Buffer is read-only» e `post-self-insert-hook`.
+ #emph[Hook.] Prima `post-self-insert-hook` (solo per `self-insert`, e non
  dopo un rifiuto o un errore: qui si aggancia `electric-pair`), poi
  `post-command-hook`, che gira anche dopo un errore. Ogni lista è la
  concatenazione degli hook del modo e di quelli globali, copiata con un solo
  lock; una funzione che fallisce non ferma le altre, e in `pre-command-hook`
  e `post-command-hook` (`run_command_hook`) viene anche tolta dall'hook,
  con un messaggio e l'errore nel log (@hook).
+ #emph[Memoria.] La forma eseguita diventa quella di `repeat`; si offre il
  tasto di ripetizione; `last-command` riceve il nome. Anche per un comando
  fallito.

== La cattura di una sequenza <cattura>

`read-key-sequence` arma `*key-capture-function*`. Il tasto successivo segue la
stessa risoluzione di un tasto normale --- la sequenza a metà si vede come
sempre --- ma al posto di eseguire il comando viene chiamata la funzione con la
sequenza, la forma che sarebbe stata eseguita (citata) e il nome della keymap
che la fornisce, o `"prefix-argument"` per `C-u`. È così che `describe-key` e
`zap-to-char` leggono un tasto: non esiste in rsedit un «leggi un tasto» che
blocchi, perché i tasti arrivano uno per giro del ciclo degli eventi.

== Il suggerimento dopo un prefisso <suggerimento-prefisso>

Una sequenza lasciata a metà, `C-x` e poi niente, è un momento che solo il
nucleo vede: un tasto che allunga una sequenza non è un comando, e nessun hook
lo segue. Per questo il nucleo dà il momento, e il Lisp il contenuto. Quando
la sequenza ha aspettato `prefix-hint-delay` secondi, l'editor chiama la
funzione di `prefix-hint-function` con i tasti scritti come li scrive
`define-key`, le colonne del frame e le righe che l'area messaggi può prendere
(`echo_area_limit`); la stringa che risponde va nell'area messaggi finché la
sequenza non finisce. Il modulo `which-key` (@mod-which-key) risponde con i
tasti che possono seguire.

`pending_keys` tiene i tasti e lo stato del suggerimento in un `PendingKeys`,
sotto lo stesso lock. Lo stato è `Inactive` a sequenza vuota. Una sequenza
a metà può essere in `Unasked(istante)`, `Following` o `Answered(testo)`. Tutto ciò che
allunga la sequenza passa da `push` e tutto ciò che la chiude da `clear`, che
sistemano anche il suggerimento: non c'è un percorso che svuoti i tasti e
dimentichi il testo.

#ref-table(
  columns: (3.4cm, 1fr),
  header: ([Momento], [Che cosa succede]),
  [un tasto allunga la sequenza], [`push` passa a `Following` se c'era un testo sullo schermo, altrimenti registra l'istante del tasto in `Unasked`. `dispatch_key_event`, ricevuto `Dispatch::Nothing`, chiama subito `ask_prefix_hint`, che chiede in `Following` o quando il ritardo è già trascorso.],
  [l'attesa], [`next_redraw_in` include `prefix_hint_due_in`, che misura `prefix-hint-delay` dall'ultimo tasto del prefisso. Il movimento del mouse e gli altri eventi senza un nuovo tasto lasciano invariata la scadenza. In `Following` la scadenza è immediata. Senza sequenza o funzione, oppure con una risposta già pronta, il suggerimento non richiede un risveglio.],
  [la scadenza], [`tick` chiama `ask_prefix_hint`: copia i tasti, rilascia il lock, chiama la funzione con un budget suo (`begin_command`) e tiene la risposta solo se i tasti sono ancora quelli. Un errore va nel log e vale come nessun testo.],
  [il frame], [`snapshot` legge `prefix_hint` accanto a `pending_input`; l'area messaggi mostra la domanda di una mappa transitoria, se c'è, poi il suggerimento, poi il messaggio.],
  [la fine della sequenza], [`clear`, da un comando, un tasto non legato, `C-g` o `abandon_pending_input`: il testo se ne va con i tasti.],
)

== Le decisioni <decisioni-tasto>

+ *Un percorso solo esegue un comando.* Il tasto, l'incolla, il mouse, la
  cattura e la macro passano tutti da `run_command_form`: un secondo percorso
  andrebbe tenuto in passo con il primo a mano, per l'undo, gli hook e
  `last-command`.
+ *Un tasto che allunga una sequenza non è un comando.* `resolve_key_sequence`
  risponde invece di eseguire. `C-x` non deve chiudere il gruppo di undo in cui
  si sta scrivendo, né spezzare in due voci una serie di `C-k`: sono cose che
  succedono tutte dopo il punto in cui la risoluzione restituisce.
+ *La sequenza a metà sta nell'editor, non in un modo.* Una keymap di modo si
  consulta prima della globale, e una sequenza cominciata sotto l'una non deve
  restare a metà nell'altra. `pending_keys` è un vettore che si riempie e si
  svuota, così il tasto che è da solo un legame non alloca nulla.
+ *La cattura segue la risoluzione vera.* `read-key-sequence` non intercetta i
  tasti prima della risoluzione: li accumula nella stessa sequenza, così un
  `C-x` a metà si vede come sempre, e devia solo al posto dell'esecuzione. Ciò
  che fa un tasto ha una sola risposta vera, quella su cui l'editor agirebbe;
  una seconda implementazione delle precedenze riporterebbe quella vecchia il
  giorno in cui l'ordine cambia.
+ *Armare la cattura è una variabile.* `*key-capture-function*` è un fatto in un
  posto solo, che il Lisp legge e imposta come ogni variabile, al prezzo di una
  ricerca per tasto; nil quando nessuno cattura. Si disarma prima di chiamare
  la funzione: una funzione che apre un buffer o fallisce non deve lasciare
  catturato anche il tasto dopo.
+ *Il tasto di aiuto dopo un prefisso è una domanda.* Una sequenza non
  associata, il cui ultimo tasto è l'ultimo di `help-key` e il cui resto è un
  prefisso vivo, chiama `describe-prefix-keys`; senza un modulo di aiuto è
  indefinita come ogni altra. La variabile si legge solo su una sequenza già
  non associata, mai su un tasto digitato.
+ *Il suggerimento vive con la sequenza.* Tasti e testo stanno sotto un
  lock, e `push` e `clear` li cambiano insieme: un testo per `C-x` non può
  ricomparire al `C-x` seguente, né restare dopo `C-g`. Costo: la risoluzione
  dei tasti tocca un campo in più. Scartato: un messaggio nell'area messaggi,
  che finisce nel log e resta finché un altro non lo copre; e un lock a parte,
  che andrebbe tenuto in passo con `pending_keys` in ogni punto che lo svuota.
+ *Il nucleo dà il momento, non un timer ripetuto.* In Emacs `which-key` è un
  timer d'inattività ripetuto che a ogni pausa guarda i tasti a metà. Qui
  servirebbero timer ripetuti, una primitiva per leggere la sequenza e una per
  mostrare un testo legato a essa, e una pausa dopo ogni tasto chiamerebbe il
  Lisp anche senza nessuna sequenza. Il nucleo chiede solo quando una sequenza
  aspetta, e il resto, che cosa mostrare, è del modulo.
+ *Un suggerimento sullo schermo segue la sequenza subito.* Se `C-x r` dovesse
  aspettare di nuovo, l'area messaggi si richiuderebbe e si riaprirebbe, e le
  finestre si sposterebbero due volte. La chiamata avviene sul percorso del
  tasto, prima del frame, così il frame dopo `r` ha già il testo nuovo.
+ *Un incolla è un comando solo.* Il terminale dice che un incolla è un
  incolla. Digitato tasto per tasto sarebbe annullato un carattere alla volta,
  e `electric-pair` accoppierebbe di nuovo ogni parentesi: arriva invece come
  `insert-pasted-text`, con un gruppo di undo, un `post-command-hook` e nessun
  `post-self-insert-hook`.
+ *Un comando fallito resta un comando.* Fermarsi all'errore saltava
  `post-command-hook` e lasciava `last-command` e la forma di `repeat` al
  comando prima: un modo che si aggiorna in quell'hook, come isearch, restava
  indietro di un comando proprio dopo un errore. In Emacs l'hook gira e
  `last-command` cambia anche dopo un errore; qui lo stesso. Restano fuori
  «Buffer is read-only», che coprirebbe il messaggio dell'errore, e
  `post-self-insert-hook`, che non avrebbe nulla di inserito su cui agire.
+ *L'errore si dice con le parole di chi legge.* Il `Debug` della forma e di
  `EvalError` --- `(call-interactively "delete-window")
  RuntimeMessage("Attempt to delete …")` --- andava a capo su due righe,
  toglieva una riga alle finestre e nominava `call-interactively` invece del
  comando. `error_text` dice le varianti come Emacs (`Wrong type argument:
  …`, `Symbol's function definition is void: …`) e lascia com'è il testo di
  `RuntimeMessage`, che l'editor scrive già per chi legge; il dettaglio va
  nel log e in `*Backtrace*`, dove serve a chi corregge. Un `report-error`
  ridefinito con due parametri riceve i primi due, così una configurazione
  scritta prima del terzo argomento continua a riferire gli errori.
+ *Un messaggio appartiene a un comando.* Con la sola scadenza un messaggio
  restava cinque secondi anche dopo il comando successivo, e una domanda come
  `Zap to char:` restava sullo schermo dopo la risposta. Cancellato
  all'inizio del comando dopo, come in Emacs, il messaggio dice sempre
  qualcosa dell'ultima cosa fatta; la scadenza resta per quello che nessun
  tasto segue. Si cancella in `run_command_form`, il percorso unico, così vale
  anche per il mouse, l'incolla e la cattura.
+ *Dopo un comando senza tasto di ripetizione non si toglie nulla.* Una mappa
  `Release` l'ha già tolta la risoluzione, passando il tasto oltre; una
  `Refuse`, una domanda, risponde con i suoi comandi, e `install_repeat_keymap`
  gira dopo ognuno: toglierla lì la toglierebbe appena ha avuto risposta.

// ===========================================================================
= Comandi e argomenti <comandi>
// ===========================================================================

== Che cos'è un comando

Per l'interprete un comando non esiste: è una funzione qualunque. Diventa un
comando quando ha una voce nel registro di `Commands` (`register_command`), che
associa al nome l'elenco degli argomenti da chiedere. Una primitiva diventa
comando registrandosi con `into.command(nome, puntatore, specifiche, DOC)`
invece che con `into.function`; una funzione Lisp con la macro `defcommand` di
`commands.lisp`:

```lisp
(defcommand greet (who) ("sGreet whom: ")
  "Say hello to WHO."
  (message "Hello, %s" who))
```

`M-x` completa solo sui nomi registrati; una funzione non registrata si può
comunque legare a un tasto, e viene chiamata senza argomenti. Il registro,
`CommandRegistry`, è una tabella dal nome del comando alle sue specifiche, già
analizzate (`ArgSpec::parse`). Le primitive del registro, `call-interactively`
e `M-x` sono in `primitives/commands.rs`.

== Le specifiche degli argomenti

#ref-table(
  columns: (1.6cm, 2.6cm, 1fr),
  header: ([Codice], [`ArgSpec`], [Valore passato al comando]),
  [`s`], [`String`], [Il testo digitato nel prompt.],
  [`n`], [`Number`], [Il testo convertito in numero; un testo non numerico viene chiesto di nuovo.],
  [`b`], [`Buffer`], [Un nome di buffer, con completamento sui buffer vivi (escluso `*Minibuffer*`).],
  [`f`], [`File`], [Un percorso, completato un componente alla volta.],
  [`p`], [`Count`], [L'argomento prefisso come numero, 1 se assente. Non chiede nulla.],
  [`P`], [`RawCount`], [L'argomento grezzo: `nil`, `(4)` per `C-u`, un numero, o il simbolo `-`. Non chiede nulla.],
  [`r`], [`Region`], [#emph[Due] valori, inizio e fine della regione attiva. Senza regione il comando è rifiutato prima di aprire qualunque prompt.],
)

== `call-interactively` e la catena degli argomenti

Il minibuffer non blocca: apre un prompt e ritorna, e la risposta arriva con un
tasto successivo. Raccogliere due argomenti non può quindi essere un ciclo: è
una catena, e lo stato tra un anello e l'altro sta nella pila dei
`PendingCommand` di `Commands`.

#canvas(height: 10.6cm)[
  #lane(1.5cm, 0cm, 10.5cm, [tasto `C-x C-f`], fill: accent.lighten(85%), w: 2.8cm)
  #lane(5.4cm, 0cm, 10.5cm, [`call-interactively`], w: 3.2cm)
  #lane(9.0cm, 0cm, 10.5cm, [`Commands`])
  #lane(12.0cm, 0cm, 10.5cm, [`minibuffer-read`], w: 2.8cm)
  #lane(14.9cm, 0cm, 10.5cm, [`find-file`])

  #msg(1.5cm, 5.4cm, 1.2cm, [`(call-interactively "find-file")`])
  #msg(5.4cm, 9.0cm, 1.65cm, [`command_specs` → `["fFind file: "]`])
  #msg(5.4cm, 9.0cm, 2.1cm, [`capture_invocation()` + `push_pending`])
  #msg(5.4cm, 9.0cm, 2.55cm, [`fill_answerable_args` → `File`])
  #msg(5.4cm, 12.0cm, 3.05cm, [titolo, confirm, complete, cancel])
  #msg(12.0cm, 5.4cm, 3.5cm, [prompt aperto: ritorna], dash: "dashed")
  #msg(5.4cm, 1.5cm, 3.95cm, [fine del comando], dash: "dashed")
  #seq-note(1.65cm, 4.25cm)[l'utente scrive il percorso: ogni carattere è un `self-insert`\ nel buffer `*Minibuffer*`; Tab chiama la funzione di completamento]
  #msg(1.5cm, 12.0cm, 5.55cm, [Invio → `minibuffer-confirm`])
  #msg(12.0cm, 5.4cm, 6.05cm, [`command_arg_confirm(testo)`])
  #msg(5.4cm, 9.0cm, 6.5cm, [`accept_pending_arg`])
  #msg(5.4cm, 9.0cm, 6.95cm, [`fill_answerable_args` → nessuno])
  #msg(5.4cm, 9.0cm, 7.4cm, [`take_pending` → `("find-file", [percorso])`])
  #msg(5.4cm, 14.9cm, 7.9cm, [`call_callable(find-file, [percorso])`])
  #msg(14.9cm, 5.4cm, 8.4cm, [valore], dash: "dashed")
  #seq-note(5.55cm, 8.7cm)[con più argomenti, al posto della chiamata\ si apre il prompt successivo: stessa funzione `advance_pending`]
]

`Invocation` --- argomento prefisso e regione --- è catturata quando il comando
inizia (`capture_invocation`), non quando l'ultimo argomento arriva, e risponde
agli argomenti `p`, `P` e `r` di tutta la catena.

Il titolo del prompt è la domanda dell'argomento (`argument_title`):
`Find file:` o, con più argomenti, `(2/2) With:`. Il nome del comando non
c'è: la domanda dice già che cosa chiede, e le colonne che il nome
prenderebbe sono della risposta. Il prompt viene aperto chiamando
`minibuffer-read` per nome, così un minibuffer alternativo serve anche gli
argomenti dei comandi. Annullare il prompt (`command_arg_cancel`) toglie il
comando dalla pila: un elenco di argomenti incompleto non arriva mai a un
comando. Un nuovo `call-interactively` senza minibuffer aperto svuota la pila
dagli orfani rimasti da prompt chiusi in altro modo.

Il comando che parte dal Return di un prompt gira dentro il comando di quel
Return, `minibuffer-confirm`. Perché `this-command` nomini lui, nei suoi hook
e nel suo errore (@esecuzione), `advance_pending` lo imposta al comando che
chiama, e `execute-extended-command`, il comando di M-x, al comando che
esegue, come fa Emacs.

Il completamento degli argomenti `b` e `f` è fatto in Rust; una funzione in
`*command-arg-completion-function*`, se impostata, lo sostituisce per tutti i tipi
ricevendo il tipo come simbolo (`buffer`, `file`, …) e il prefisso.

== Le decisioni <decisioni-comandi>

+ *Un comando è un'idea dell'editor, non dell'interprete.* Un comando è
  qualcosa che si raggiunge con `M-x` o con un tasto, e di cui l'editor sa
  chiedere gli argomenti: un nome di file con il completamento, un buffer, un
  numero. Per un interprete che non sa di stare in un editor non significa
  nulla. Così l'interprete non ne sa niente: un comando è una funzione
  qualunque con una voce nel registro, `(find-file "/tmp/x")` da Lisp è una
  chiamata come le altre, e né il tipo `Lambda` né `eval` devono sapere che i
  comandi esistono.
+ *Le specifiche si analizzano alla registrazione.* Un codice sbagliato, come
  `"zFind file: "`, diventa un errore all'avvio dell'editor invece di una
  sorpresa la prima volta che qualcuno esegue il comando. Per la stessa
  ragione un testo dopo `p`, `P` o `r`, che non chiedono nulla, è un errore e
  non un dettaglio da ignorare.
+ *Prefisso e regione si fissano quando il comando comincia.* Gli argomenti
  non arrivano tutti insieme: uno chiesto arriva qualche tasto dopo, da un
  minibuffer che per aprirsi ha cambiato buffer. Quando arriva l'ultimo, la
  regione appartiene a un altro buffer e l'argomento prefisso è già stato
  cancellato per il comando successivo. All'inizio sono invece ciò che
  l'utente intendeva: `C-u 4 M-x foo` passa quattro a `foo`, per quanto a
  lungo resti aperto il prompt.
+ *I comandi in attesa sono una pila.* Un comando può cominciare mentre un
  altro sta ancora chiedendo i suoi argomenti (`M-x` dentro un prompt), e i
  due devono chiudersi nell'ordine inverso a quello in cui sono cominciati. Un
  posto solo perderebbe il primo.

// ===========================================================================
= Minibuffer, password e ricerca incrementale <minibuffer>
// ===========================================================================

== Il minibuffer

Il meccanismo del minibuffer è in Rust perché troppe cose ne dipendono ---
`M-x`, `M-:`, gli argomenti dei comandi --- per affidarlo a un file Lisp che
potrebbe mancare. L'aspetto, invece, è sostituibile: `minibuffer-read` chiama la
funzione contenuta in `*minibuffer-read-function*`, che per impostazione
predefinita è `default-minibuffer-prompt`. `feature/minibuffer.rs` installa
`minibuffer-mode`, con i tasti e gli hook di un prompt, e tiene lo stato del
prompt aperto e la storia; le primitive sono in `primitives/minibuffer.rs`.

```lisp
(minibuffer-read PROMPT ON-CONFIRM ON-CHANGE ON-CANCEL [MODE [HISTORY-KEY]])
```

#ref-table(
  columns: (3.4cm, 1fr),
  header: ([Argomento], [Significato]),
  [`ON-CONFIRM`], [Chiamata con il testo finale quando si preme Invio, #emph[dopo] la chiusura del prompt.],
  [`ON-CHANGE`], [Nonostante il nome, è la funzione di completamento: riceve il testo e restituisce i candidati, che sostituiscono tutto il testo, oppure `(START CANDIDATI)`, che lo sostituiscono dal carattere START in poi. È chiamata al primo Tab dopo ogni modifica; i Tab successivi scorrono i candidati, o li consegnano a `*completion-read-function*` se impostata (è ciò che fa `completion.lisp`).],
  [`ON-CANCEL`], [Chiamata senza argomenti quando si preme Esc.],
  [`MODE`], [Il modo del buffer del prompt (predefinito `minibuffer-mode`); `isearch-mode` per la ricerca.],
  [`HISTORY-KEY`], [La chiave della storia (`M-p`, `M-n`); per default il testo del prompt, così ogni prompt ha una storia senza chiederla. Fino a `history-length` voci, 100 per default.],
)

`default-minibuffer-prompt` legge MODE e KEY con `optional_name`, per cui nil
è assente come un argomento lasciato fuori, salva le callback in variabili globali
(`*minibuffer-on-confirm*`, `*minibuffer-on-change*`, `*minibuffer-on-cancel*`,
`*minibuffer-previous-buffer*`, …) e apre la finestra del prompt con
`open_prompt_window`: non una flottante ma una divisione, larga quanto il
frame e alta `minibuffer-lines` righe (1), in fondo, sopra l'area dei
messaggi, come in Emacs. Il testo che si sta cercando o modificando resta
così in vista sopra il prompt. La domanda non è un titolo: sta nel margine
della finestra, al posto dei numeri di riga (`prompt_columns`,
`prompt_cells`, @composizione), e la risposta comincia dopo. Alla risposta
restano almeno 20 colonne, o metà finestra se è più stretta: una domanda più
lunga si accorcia al centro con `…` e tiene la coda, il `(yes or no)` che dice
come rispondere. Un valore senza
senso in `minibuffer-lines` vale 1 (`sized`): un prompt si apre sempre.
Chiudere il buffer chiude la finestra e ridà il focus a quella che lo aveva.
Il prompt flottante al centro del frame è un'altra funzione, in Lisp,
`floating-minibuffer-prompt` (@mod-minibuffer), che usa le stesse variabili
e le stesse primitive. Ogni prompt usa lo stesso
buffer, `*Minibuffer*` (`PROMPT_BUFFER`): per questo ne è aperto uno alla volta.
Un secondo prompt, chiesto mentre il primo è aperto, viene rifiutato con errore,
come in Emacs senza enable-recursive-minibuffers. Nel prompt `C-g`, come Esc,
è `minibuffer-cancel`: la mappa di `minibuffer-mode` lo lega e vince sul
`keyboard-quit` globale, che dei prompt non sa nulla. Mentre la striscia dei
completamenti è aperta, la sua mappa transitoria lo prende per prima: il primo
`C-g` chiude la striscia, il secondo il prompt.
Ciò che Tab, la storia e un completamento scelto mettono nel prompt passa da
`replace_minibuffer_from`. Scrive nel buffer `*Minibuffer*` per nome, qualunque
sia il buffer corrente, e risponde se c'era un prompt in cui scrivere: senza,
`minibuffer-choose-completion` risponde nil e non tocca nulla. Sostituisce
la risposta da un carattere alla fine, non solo il testo prima del punto, e lo
fa dalle due porte, `delete_range` e `insert_text` (@due-porte): la
sostituzione è un passo d'annullamento come lo scrivere, e il punto va in fondo
alla risposta. La storia sostituisce dal primo carattere
(`set_minibuffer_content`); un completamento da dove dicono i suoi candidati.

Dove vanno i candidati lo decide ON-CHANGE, e una riga fatta di parti --- il
nome di un comando e il suo argomento, come la riga `:` di Vim --- completa
solo l'ultima: `(START CANDIDATI)` lascia com'è il testo prima di START, e la
striscia mostra `main.rs`, non `e main.rs`. La risposta si legge in un punto
solo, `ask_candidates`, che la primitiva `minibuffer-candidates` offre al Lisp:
il primo elemento di una lista di candidati è una stringa o una coppia, mai un
numero, e così le due forme si distinguono. Tiene insieme la lista
(`*minibuffer-completions*`), il testo per cui è stata chiesta
(`*minibuffer-completions-for*`) e il suo inizio
(`*minibuffer-completion-start*`): un secondo Tab sullo stesso testo riusa la
lista con il suo inizio, mai con quello di un'altra. Lo spazio scritto dopo il
nome sposta l'inizio, e la striscia, che a un prompt richiede i candidati a
ogni modifica, lo segue. Senza striscia, Tab scorre i candidati confrontando
con il testo da START in poi, e prende il valore anche di una coppia
`(VALORE . DESCRIZIONE)`.

Un worker di sfondo non può aprire un prompt: `minibuffer-read` controlla
`in_worker()` e rifiuta con un errore, perché il tasto che risponderebbe
arriverebbe in mezzo a ciò che l'utente sta facendo.

== La ricerca incrementale <ricerca-incrementale>

`C-s` apre un prompt in `isearch-mode` e ricorda dove era il punto. Da lì il
lavoro lo fa il `post-command-hook` di quel modo: ogni comando eseguito mentre
il prompt è aperto --- ogni carattere scritto, ogni cancellazione --- provoca
un giro di `isearch-update`, che ripete la ricerca e sposta il punto. Non serve
un ciclo «leggi un tasto», che in rsedit non esiste. Le primitive sono in
`primitives/isearch.rs`: i quattro comandi che cominciano una ricerca e ciò su
cui gira una ricerca aperta. Dove va il punto, che cosa è scritto nel prompt e
come si prepara una ricerca sono in `feature/isearch.rs`, con `isearch-mode` e
`case_fold`, la sola lettura di `case-fold-search`.

#key[
  Mentre il prompt è aperto il buffer corrente è il minibuffer. Tutto ciò che
  riguarda la ricerca lavora quindi sul buffer cercato #emph[per nome], preso
  dallo stato della sessione (`Isearch`) in `Runtime`. Una modifica che usasse il
  buffer corrente cercherebbe nella riga del prompt; il test
  `an_isearch_searches_the_file_not_the_prompt` esiste per questo. Lo stato della
  sessione e l'algoritmo di ricerca sono descritti nel @testo.
]

== Il prompt delle password <password>

`read-passwd` chiede una password nel minibuffer senza mostrarla. Il prompt è
un prompt come gli altri, aperto da `minibuffer-read` e quindi dal lettore che
`*minibuffer-read-function*` nomina, in un modo suo, `read-passwd-mode`; ma la
risposta non è nel buffer. `feature/password.rs` tiene il tipo `Secret`, lo
stato del prompt aperto (`PasswordPrompt`), il modo e la cache;
`primitives/password.rs` le primitive: l'apertura, i comandi del modo,
`process-send-password` e la cache.

#canvas(height: 4.2cm)[
  #node(2.2cm, 0.8cm, 3.4cm, 0.9cm, [tasto \ (`self-insert` del modo)], fill: accent.lighten(85%))
  #node(7.4cm, 0.8cm, 4.4cm, 0.9cm, [`PasswordPrompt` \ nei dati di `*Minibuffer*`])
  #node(13.2cm, 0.8cm, 4.0cm, 0.9cm, [`Secret` \ `Vec<char>` azzerato])
  #node(7.4cm, 3.0cm, 4.4cm, 0.9cm, [testo del buffer: `***` \ (`adopt_text`, sola lettura)], fill: paper)
  #node(13.2cm, 3.0cm, 4.0cm, 0.9cm, [Invio: callback, \ processo o cache], fill: accent.lighten(85%))
  #carrow((3.9cm, 0.8cm), (5.2cm, 0.8cm))
  #carrow((9.6cm, 0.8cm), (11.2cm, 0.8cm))
  #carrow((7.4cm, 1.25cm), (7.4cm, 2.55cm), label: [`redraw`], dx: 0.6cm)
  #carrow((13.2cm, 1.25cm), (13.2cm, 2.55cm), label: [`reveal`, `bytes_with`], dx: 1.2cm)
]

- *Il segreto.* `Secret` è un `Vec<char>` che non lascia copie: lo spazio si
  fa prima di inserire, e quando deve crescere i caratteri passano in una
  memoria nuova e la vecchia si sovrascrive prima di restituirla; ciò che si
  cancella si sovrascrive dove la coda lo lascia; il `Drop` sovrascrive tutto.
  Le scritture sono volatili, che il compilatore non può togliere. `Debug`
  dice quanti caratteri ha, mai quali. Ciò che ne esce è del chiamante:
  `reveal` fa una `String`, `bytes_with` i byte per un processo.
- *Dove sta.* Lo stato del prompt aperto sta nei dati del buffer
  `*Minibuffer*`, sotto `PROMPT_DATA`: se ne va, e si azzera, quando il buffer
  si chiude, comunque si chiuda. `is_password_prompt` risponde se il buffer
  corrente è un prompt di password, e lo chiedono le difese elencate sotto.
- *Il buffer mostra soltanto.* Dopo ogni comando del modo, `redraw` mette nel
  buffer un `read-hide-char` per carattere, niente, o la password quando Tab la
  mostra, con `adopt_text`: come il testo di un file letto, senza record
  d'annullamento e senza le due porte (@due-porte). Il buffer è in sola
  lettura (`set_read_only`), e così ogni altro comando che scrive --- un
  `insert`, un `yank`, un `undo`, la storia --- è rifiutato dalle porte. Il
  punto si muove: i comandi di movimento globali funzionano sulle stelle, e i
  comandi del modo leggono il cursore dal punto, perché c'è un carattere per
  carattere. Senza carattere da disegnare il buffer è vuoto e il cursore sta in
  fondo.
- *I tasti.* Il gestore dei caratteri della mappa di `read-passwd-mode` è
  `read-passwd-self-insert`; Invio, Backspace, `C-d`, `C-k`, `C-u`, `C-y` e Tab
  sono comandi del modo, Esc e `C-g` `minibuffer-cancel`. La stessa mappa è
  anche la mappa locale del buffer, perché una mappa locale viene prima del
  lettore dell'argomento prefisso (@tasto): così `C-u` cancella la password,
  come in Emacs, invece di cominciare un argomento che nessuno prenderebbe.
- *La conferma.* `read-passwd-confirm` toglie lo stato dal buffer prima di
  chiuderlo, applica il DEFAULT a una risposta vuota e, con CONFIRM, riapre il
  prompt con la prima risposta nello stato nuovo; la `Request`, ciò che è stato
  chiesto, passa da un prompt all'altro in un `Arc`. Poi fa ciò che la
  richiesta dice (`Answer`): chiama la funzione con una stringa, mettendo prima
  il segreto in cache se c'è una chiave, oppure scrive i byte nell'input del
  processo, o, per una domanda di ssh (`Answer::Reply`), all'eseguibile che
  ssh ha avviato (@remoto-askpass), senza fare una stringa Lisp.
  `minibuffer-confirm`, in un prompt di
  password, fa lo stesso: ciò che il buffer contiene non è la risposta.
- *Il lettore.* Un lettore che apre il buffer in un altro modo mostrerebbe la
  password: `read-passwd` guarda il modo del buffer dopo che il lettore è
  tornato, e se non è il suo chiude il prompt e dà errore.

Le difese fuori dal modo sono quattro, ognuna una riga nel punto per cui
passa tutto ciò che difende:

#ref-table(
  columns: (4.2cm, 1fr),
  header: ([Dove], [Che cosa]),
  [`EditorState::kill`], [Ogni kill e ogni copia, e la clipboard di sistema con loro: dal prompt di password non si uccide nulla, nemmeno la password mostrata. `copy-rectangle-as-kill`, che tiene il blocco senza passare dal kill ring, ha la stessa difesa.],
  [`record_keys`], [La registrazione di una macro non tiene i tasti scritti nel prompt, Invio compreso.],
  [`replay_keys`], [Una macro non si riproduce in un prompt di password, e si ferma quando ne apre uno: i tasti che seguono finirebbero nella password.],
  [`handle_paste`], [Ciò che si incolla va nella password, senza i ritorni a capo, e non come comando: la forma di un comando, con il testo dentro, resta come l'ultima eseguita, quella che `repeat` ripete.],
)

La cache è `PasswordCache`, in un compartimento suo dietro un mutex
(`passwords_mut`): una mappa da chiave a `Secret` con la scadenza.
`password-cache-expiry` secondi dopo l'aggiunta una voce non si dà più; si
sovrascrive alla prima lettura della cache o al primo tasto
(`handle_key_event`), invece di un timer, che l'editor non ha.

== Le decisioni <decisioni-minibuffer>

+ *Il minibuffer e la ricerca incrementale sono in Rust.* La politica
  dell'editor sta in `core/lisp/`, dove si ridefinisce o si toglie; queste due
  sono le eccezioni, per la stessa ragione: troppe cose ne dipendono. `M-x`,
  `M-:`, `find-file`, la ricerca e la sostituzione sono un prompt con una
  callback diversa, e un file che non si carica lascerebbe un editor che non sa
  fare una domanda. La keymap di `isearch-mode` è la prima consultata mentre il
  prompt è aperto, e senza di lei i tasti non vorrebbero dire ciò che il prompt
  dice. Una terza candidata dovrebbe portare lo stesso argomento: «sarebbe più
  veloce in Rust» non lo è.
+ *Il prompt delle password è la terza, per un'altra ragione.* Non perché
  troppe cose ne dipendano, ma perché la password non deve passare da nulla
  che il Lisp raggiunga: una stringa di risp è immutabile e condivisa, e non si
  azzera; una variabile si legge da chiunque; un buffer ha l'annullamento, il
  kill ring e la storia. In Rust il segreto sta fuori da tutto questo, e le
  difese sono nei punti da cui passa ogni kill, ogni macro e ogni incolla.
  Scartato: il testo vero nel buffer e le stelle solo nel disegno, come il
  `read-passwd-mode` di Emacs 29, che lascia la password a ogni comando che
  legge il buffer e chiede un aggancio nuovo nella composizione.
+ *La password non è mai nel buffer, salvo quando si chiede di vederla.* Tab
  la mostra mettendola nel buffer, che resta in sola lettura e da cui non si
  uccide nulla: è ciò che l'utente ha chiesto, e mostrarla altrove, nel
  disegno, sarebbe un secondo meccanismo per un caso solo. Costa che ciò che
  Tab ha mostrato resti, finché la memoria non è riusata, nel testo vecchio
  del buffer, che non si azzera.
+ *Una macro si ferma al prompt.* La macro non ha la password, e la
  riproduzione non può scriverla; continuare scriverebbe nella password i tasti
  registrati dopo. Fermarsi e lasciare il prompt aperto è la sola scelta che
  non sbaglia in silenzio; Emacs registra la password nella macro.
+ *`read-hide-char` è una stringa, e nil non disegna nulla.* risp non ha
  caratteri, e una stringa vuota o nil che valessero `*`, come il nil di
  Emacs, toglierebbero il modo di non mostrare nemmeno la lunghezza, come fa
  sudo in un terminale.
+ *La cache scade senza timer.* L'editor non ha un `run-at-time`: la scadenza
  è un istante nella voce, controllato a ogni lettura, e ogni tasto toglie le
  voci scadute, così una password non resta in memoria molto oltre la sua ora
  nemmeno se nessuno la chiede più.
+ *Il meccanismo in Rust, l'aspetto sostituibile.* `minibuffer-read` chiama la
  funzione che `*minibuffer-read-function*` nomina, e ogni chiamante usa quella
  che vi si mette: un meccanismo scritto in Rust non lega il prompt che si
  vede. Scartato: un prompt fisso.
+ *Le primitive stanno in `primitives/`, senza eccezioni.* `feature/` tiene i
  meccanismi che le primitive guidano e i modi che ognuna installa: una keymap
  che deve esistere qualunque cosa si carichi è un fatto dello stesso tipo dei
  meccanismi che lega. Così «dov'è definita questa primitiva» ha sempre la
  stessa risposta.
+ *Le variabili del prompt si scrivono con `setq`.* `Env::set_variable` crea
  sempre un legame nuovo nell'ambiente che riceve: da una primitiva chiamata con
  un ambiente suo, il globale, `*minibuffer-on-confirm*` per esempio,
  resterebbe nascosto alle letture che seguono. `setq` aggiorna il legame dove
  sta, e ne crea uno solo se non c'è.
+ *La storia di un prompt sta sotto il suo testo.* Ogni prompt ha una storia
  senza che un solo chiamante cambi: `M-x`, `find-file`, `switch-to-buffer` e
  ciò che un modulo chiede sono tutti `minibuffer-read`, e una storia solo per
  chi la chiede sarebbe una storia su cui non si conta. Costa che due prompt
  con le stesse parole condividano un anello, che di solito è giusto, e
  HISTORY-KEY lo evita. Il cammino nella storia si dimentica quando un prompt
  si apre e quando si chiude; le voci restano.
+ *La storia in tre grafie, senza condizioni.* `C-p` e `C-n`, che in un prompt
  di una riga non hanno altro da fare; `M-p` e `M-n`, quelli di Emacs; le
  frecce. La striscia dei completamenti lega `C-n`, `C-p` e le frecce con una
  keymap transitoria, consultata prima di ogni altra (@keymap): mentre è aperta
  li prende lei, e quando si chiude tornano al prompt. Nessuna delle due guarda
  l'altra, ed è la sola soluzione che resta vera quando una terza vorrà gli
  stessi tasti.
+ *La ricerca incrementale è un modo del prompt.* Non c'è una lettura bloccante
  di un tasto: i tasti arrivano uno per giro del ciclo degli eventi, e il ciclo
  «leggi, estendi, cerca» non si scrive come un ciclo. Il `post-command-hook`
  scatta una volta per comando, dopo, e solo nel modo del buffer corrente: è «il
  modello può essere cambiato, guarda di nuovo». Un modo suo perché
  `minibuffer-mode` è di tutti i prompt, e un hook appeso lì dovrebbe chiedersi
  ogni volta se il prompt è il suo. Non sostituisce il minibuffer: Invio ed Esc
  restano i suoi comandi, e la chiusura passa da `minibuffer-cleanup`.
+ *Il buffer cercato si nomina.* Mentre il prompt è aperto il buffer corrente è
  il prompt, e tutto ciò che riguarda la ricerca lavora sul buffer che la
  sessione nomina: è la cosa che una modifica sbaglierebbe più facilmente.
+ *`case-fold-search` si legge in un posto solo.* La ricerca incrementale, la
  sostituzione, occur, grep e `scan-buffer` leggono la stessa variabile con la
  stessa funzione: una variabile che due comandi leggessero in modo diverso
  sarebbe peggio di qualunque valore predefinito. Non legata vale attiva, così
  un file che non si carica non spegne per omissione la ricerca senza
  maiuscole.

// ===========================================================================
= I buffer <buffer>
// ===========================================================================

== La struttura `Buffer`

#ref-table(
  columns: (3.2cm, 1fr),
  header: ([Campo], [Contenuto]),
  [`name`, `file_path`], [Nome e file visitato.],
  [`text: B`], [Il testo, tramite `BufferTrait` (oggi `GapBuffer`). Contiene anche il punto (il cursore).],
  [`is_modified`], [Modificato rispetto al disco.],
  [`current_mode`], [Il nome del modo maggiore; decide keymap, hook, grammatica e tabella sintattica.],
  [`undo`], [`UndoHistory`: gruppi fatti e disfatti (@undo).],
  [`mark: Option<Mark>`], [Posizione e flag `active`; la regione è tra mark attivo e punto.],
  [`overlays`], [`OverlayTable`: facce su intervalli, per categoria, che seguono le modifiche.],
  [`virtual_text`], [Testo mostrato in una posizione senza essere nel buffer (suggerimenti, anteprime).],
  [`version`], [Incrementata da ogni modifica: un risultato calcolato su un'altra versione viene rifiutato.],
  [`changed`], [L'argomento emesso a ogni modifica del testo: il `buffer-changed` dell'editor, da quando il buffer vi entra (@argomenti).],
  [`syntax`, `scan`], [Cache della colorazione e della scansione delle espressioni.],
  [`file_stamp`, `stale`], [Timbro (istante di modifica e lunghezza) del file all'ultima lettura o scrittura; flag «cambiato sotto di noi».],
  [`auto_saved_at`], [Versione scritta nell'ultimo salvataggio automatico.],
  [`data`], [`HashMap<String, Box<dyn Any>>`: dati che altre parti appendono al buffer e che muoiono con lui.],
  [`writer`], [Il lavoro che scrive nel buffer da un thread suo (un comando di shell, una ricerca); chiudere il buffer lo ferma.],
  [`minor_modes`], [I modi minori accesi, nell'ordine di accensione, ognuno con la sua etichetta (@modi-minori). Con `read-only-mode` tra loro il buffer rifiuta le modifiche: `Buffer::read_only`, controllato alle due porte.],
)

== `BufferTrait` e `GapBuffer` <gap-buffer>

`BufferTrait` è l'unica cosa che il resto dell'editor può assumere sul testo:
lunghezza, carattere in una posizione, punto in coordinate lineari e in
(riga, colonna), conversioni tra le due, spostamenti del punto, inserimento e
cancellazione di un carattere #emph[al punto], righe, `clear`. Gli
spostamenti e le conversioni lavorano in caratteri, non in byte. Ciò che ogni
implementazione deve fare è scritto una volta sola, per un `B` qualunque, in
`buffer_conformance_tests`: una seconda implementazione è una riga in fondo a
quel file, e arriva già provata. Il trait chiede anche `Clone`, che
`GapBuffer` deriva: una copia del testo, del buco e dell'indice delle righe.

`GapBuffer` tiene un `Vec<char>` con un buco al punto: inserire e cancellare
lì costa O(1), spostare il punto costa la distanza percorsa. Accanto al testo
tiene un indice delle posizioni fisiche dei `\n`, diviso in prima e dopo il
buco: poiché le posizioni fisiche non cambiano quando il buco cresce o si
restringe, scrivere un carattere aggiorna l'indice in O(1).

#estratto("buffer/gap_buffer.rs")[
```rust
pub struct GapBuffer {
    data: Vec<char>,                 // testo e buco nello stesso vettore
    gap_start: usize,                // primo indice del buco = posizione del punto
    gap_end: usize,                  // primo indice dopo il buco
    newlines_before: Vec<usize>,     // posizioni fisiche dei \n prima del buco
    newlines_after: VecDeque<usize>, // posizioni fisiche dei \n dopo il buco
}
fn insert(&mut self, c: char) {
    if self.gap_start == self.gap_end { self.gap_grow(); }   // buco esaurito: raddoppia
    self.data[self.gap_start] = c;
    if c == '\n' { self.newlines_before.push(self.gap_start); }
    self.gap_start += 1;
}
```
]

Spostare il punto vuol dire spostare il buco: `move_gap` copia con
`copy_within` i caratteri che il buco deve scavalcare dall'altra parte, e
sposta tra le due metà dell'indice i ritorni a capo che attraversano il buco,
correggendone la posizione fisica della larghezza del buco. Un ritorno a capo
non cambia mai posizione fisica per un inserimento o una cancellazione al
punto, ed è questo che rende O(1) l'aggiornamento dell'indice durante la
digitazione. La posizione #emph[logica] del k-esimo ritorno a capo è
`newlines_before[k]` se k cade nella prima metà, altrimenti la posizione fisica
nella seconda metà meno la larghezza del buco; `line_start(riga)` è la
posizione del ritorno a capo precedente più uno. `cursor_1d_to_2d` trova la riga
di una posizione con una ricerca binaria nell'indice. Per il punto non serve
nemmeno quella: il punto è il buco, e i ritorni a capo prima del buco sono
proprio `newlines_before`, quindi `cursor_pos` legge la riga dalla sua
lunghezza e la colonna dalla distanza dal suo ultimo elemento, in tempo
costante. Lo chiede ogni fotogramma, per ogni finestra: con un conteggio dei
caratteri dall'inizio del buffer costava, in un file di 8 MB con il punto in
fondo, circa 17 ms a chiamata.

#canvas(height: 2.6cm)[
  #node(1.2cm, 0.8cm, 1.6cm, 0.7cm, [`d a t`], fill: paper)
  #node(3.6cm, 0.8cm, 3.2cm, 0.7cm, [buco (gap)], stroke-colour: dim)
  #node(6.2cm, 0.8cm, 2.0cm, 0.7cm, [`i \n x`], fill: paper)
  #note(3.0cm, 1.3cm)[`gap_start` = punto]
  #note(10.0cm, 0.3cm)[`newlines_before: Vec<usize>`]
  #note(10.0cm, 0.8cm)[`newlines_after: VecDeque<usize>` (posizioni fisiche)]
  #note(0.2cm, 1.9cm)[un carattere costa 4 byte (`char`); il buco cresce raddoppiando quando si esaurisce]
]

== Le due porte <due-porte>

Ogni primitiva che cambia il testo passa da `edits::insert_text` o da
`edits::delete_range`. È la proprietà su cui si reggono undo, overlay, cache e
sola lettura: una nuova primitiva di modifica li ottiene tutti per il solo
fatto di non poter evitare le porte.

#canvas(height: 6.4cm)[
  #node(3.3cm, 0.45cm, 6.2cm, 0.7cm, [`insert_text(buf, at, s)` / `delete_range(buf, a, b)`])
  #carrow((3.3cm, 0.8cm), (3.3cm, 1.2cm))
  #node(3.3cm, 1.6cm, 6.2cm, 0.7cm, [`read_only()`? → rifiuta (`false`)], fill: warm.lighten(85%))
  #carrow((3.3cm, 1.95cm), (3.3cm, 2.35cm))
  #node(3.3cm, 2.75cm, 6.2cm, 0.7cm, [`undo.record_insert` / `record_delete` (con il testo tolto)])
  #carrow((3.3cm, 3.1cm), (3.3cm, 3.5cm))
  #node(3.3cm, 3.9cm, 6.2cm, 0.7cm, [mark disattivato; overlay e testo virtuale adattati])
  #carrow((3.3cm, 4.25cm), (3.3cm, 4.65cm))
  #node(3.3cm, 5.05cm, 6.2cm, 0.7cm, [modifica del testo; `is_modified = true`])
  #carrow((6.4cm, 5.05cm), (8.6cm, 5.05cm))
  #node(12.3cm, 5.05cm, 7.2cm, 1.4cm, [`changed(buf, at)`:\ `version += 1`;\ `syntax.invalidate_from(riga)`, `truncate`;\ `scan.invalidate_from(riga)`; `changed.emit()`], fill: paper)
  #note(8.6cm, 1.0cm)[Entrambe restituiscono `bool` con `#[must_use]`:\ chi chiama deve dire all'utente se il buffer ha rifiutato\ (`"Buffer is read-only"`).]
  #note(8.6cm, 2.6cm)[Il mark non viene spostato: una modifica lo disattiva,\ e un mark attivo non può quindi aver subito modifiche.\ La posizione resta per `exchange-point-and-mark`.]
]

#estratto("primitives/edits.rs")[
```rust
pub(crate) fn insert_text<B: BufferTrait>(
    buf: &mut Buffer<B>, at: usize, content: &str,
) -> bool {
    if buf.read_only() { return false; }
    if content.is_empty() { return true; }
    let at = at.min(buf.text.len());
    let point = buf.text.cursor_pos_1d();
    let inserted = content.chars().count();
    buf.undo.record_insert(at, inserted, point);          // 1. la storia
    buf.mark = deactivated(buf.mark);                     // 2. la regione
    buf.overlays.adjust_for_insert(at, inserted);         // 3. ciò che è ancorato al testo
    buf.virtual_text.adjust_for_insert(at, inserted);
    undo::apply_insert(&mut buf.text, at, content);       // 4. il testo
    buf.is_modified = true;
    changed(buf, at);                                     // 5. versione e cache
    true
}
pub(crate) fn changed<B: BufferTrait>(buf: &mut Buffer<B>, at: usize) {
    buf.version = buf.version.wrapping_add(1);
    let line = buf.text.cursor_1d_to_2d(at.min(buf.text.len())).0;
    buf.syntax.invalidate_from(buf.version, line);
    buf.syntax.truncate(buf.text.line_count());
    buf.scan.invalidate_from(buf.version, line);
    buf.changed.emit();                                   // sveglia chi aspetta
}
```
]

`delete_range` ha la stessa forma. Ordina e limita gli estremi, copia il testo
che sta per togliere (tutto il buffer con `to_string`, una porzione con
`slice`), lo consegna a `record_delete` --- è l'unico modo in cui l'undo potrà
rimetterlo --- e poi adatta overlay e testo virtuale, cancella e chiama
`changed` dalla posizione di partenza. L'ordine conta: la storia registra lo
stato #emph[prima] della modifica, gli overlay vengono spostati con gli stessi
numeri che descrivono la modifica, e la versione cambia per ultima, così
nessun lettore può vedere la versione nuova insieme al testo vecchio (tutto
avviene sotto lo stesso lock di scrittura del buffer). Le porte non scrivono
messaggi: un rifiuto lo riferisce chi le chiama, con `edited`, dopo la closure
del buffer (@primitive-modifica).

Undo e redo passano da una terza porta, `edits::replay`: rifiuta un buffer in
sola lettura (`Replayed::Refused`, che chi chiama riferisce con `edited`), fa
applicare a `UndoHistory` l'inverso del gruppo e, per ogni modifica che la
storia sta per fare, sposta overlay e testo virtuale come le due porte, con gli
stessi `adjust_for_insert` e `adjust_for_delete`; poi disattiva il mark, segna
il buffer modificato e chiama `changed` da `Applied::from`. Non registra nulla:
l'inverso lo scrive la storia stessa (@undo). Ne passano `undo`, `redo` e il
passo indietro di `query-replace` (`replace_back`).

Le tre porte dicono ogni modifica, prima che il testo si muova, anche a chi la
guarda: `Buffer::touched`, un `Watchers`, la piccola lista di chi guarda, ognuno
con la sua chiave e il suo `Touched` (`buffer/touched.rs`). `track-changes-begin`
accende quello della sua `KEY`, `track-changes-end` lo spegne restituendo ciò che
è cambiato, e gli altri restano: così Vim guarda una sessione di Insert senza
nome (la chiave nil) e un modulo, nello stesso buffer, sotto la sua, senza che
l'uno tolga all'altro ciò che guarda. La chiave è il nome del simbolo, una
stringa, perché il buffer non conosca il Lisp; una lista e non una mappa, perché
chi guarda sono uno o due e la porta li avvisa tutti. Ogni `Touched` tiene due
numeri, quanti caratteri all'inizio e quanti
alla fine nessuna modifica ha raggiunto, e il testo che il tratto fra i due
aveva quando la guardia è cominciata: una modifica fuori dal tratto lo allarga,
e il testo che aggiunge è letto lì, dalla porta, prima della modifica; fuori dal
tratto il testo è ancora quello di allora. La fine confronta il tratto di prima
con quello di adesso come `string-diff` confronterebbe i due testi interi, ma
costa quanto il tratto, non quanto il file; il testo tolto (`removed_text`, il
quarto elemento della risposta) è la parte del tratto di prima fra il prefisso e
il suffisso comuni. La terza porta non può leggere il testo che la storia sta
scrivendo: un undo dentro il tratto non costa nulla, uno che ne esce fa del
tratto intero il cambiamento, e il testo tolto non si sa più (nil), come dopo
una rilettura. È ciò che Vim usa per sapere che cosa ha scritto una sessione di
Insert (@mod-vim).

Un percorso solo oggi scavalca le porte, e di proposito: `adopt_text` (lettura
di un file, `revert-buffer`, ricarica dal watcher) sostituisce tutto il testo e
fa a mano ciò che le porte farebbero: incrementa la versione, invalida
entrambe le cache dalla riga 0, svuota overlay, testo virtuale, mark e storia
dell'undo (conservandone il limite), riporta il punto alla stessa riga e
colonna. Un testo che arriva dal disco non è una modifica da annullare; per chi
guarda le modifiche, invece, è cambiato tutto.

== Undo <undo>

La storia registra #emph[modifiche], non fotografie: un inserimento è
`Inserted { at, len }`, una cancellazione `Deleted { at, text }`. Un gruppo
è l'insieme delle modifiche di un comando, con la posizione del punto prima
della prima modifica. Disfare applica l'inverso del gruppo e produce il
gruppo che lo rifarebbe; rifare è la stessa operazione sull'altra pila.

#canvas(height: 5.6cm)[
  #node(2.6cm, 0.5cm, 4.8cm, 0.8cm, [`run_command_form`], fill: paper)
  #carrow((2.6cm, 0.9cm), (2.6cm, 1.35cm))
  #node(2.6cm, 1.85cm, 4.8cm, 1.0cm, [`begin_command(self-insert?)`\ `CURRENT` = nuova epoca globale])
  #carrow((5.0cm, 1.85cm), (6.9cm, 1.85cm))
  #node(10.6cm, 1.85cm, 7.2cm, 1.2cm, [prima modifica con un'epoca diversa da quella\ del gruppo aperto → `boundary()`: il gruppo va in `done`\ salvo serie di digitazione sotto i 20 caratteri])
  #carrow((10.6cm, 2.45cm), (10.6cm, 3.0cm))
  #node(10.6cm, 3.5cm, 7.2cm, 1.0cm, [`Inserted` adiacente all'ultimo → unito\ (cento tasti = una voce)])
  #node(2.6cm, 4.0cm, 4.8cm, 1.0cm, [`done: Vec<Group>`\ `undone: Vec<Group>`], fill: paper)
  #note(0.2cm, 4.75cm)[una nuova modifica svuota `undone`: nessun albero dei rami]
]

Le due funzioni che decidono i gruppi sono queste:

#estratto("buffer/undo.rs")[
```rust
pub(crate) fn begin_command(amalgamating_kind: bool) {      // chiamata da run_command_form
    if PINNED.get() > 0 { return; }      // dentro una macro: un gruppo solo
    CURRENT.with(|current| {
        let previous = current.get();
        current.set(Command {
            epoch: NEXT_EPOCH.fetch_add(1, Ordering::Relaxed),
            amalgamating_kind,
            joins_previous: amalgamating_kind && previous.amalgamating_kind,
        });
    });
}

fn push(&mut self, change: Change, point: usize) {            // ogni modifica passa da qui
    self.undone.clear();                                       // niente albero dei rami
    let command = current_command();
    if self.open.is_some() && command.epoch != self.open_epoch
        && !(command.joins_previous && self.open_insert_len() < AMALGAMATION_LIMIT)
    {
        self.boundary();                 // il gruppo aperto va in `done`
    }
    self.open_epoch = command.epoch;
    self.bytes += change.weight();                             // byte di testo cancellato
    let group = self.open.get_or_insert_with(|| Group { changes: Vec::new(), point });
    if let Change::Inserted { at, len } = change
        && let Some(Change::Inserted { at: prev_at, len: prev_len }) =
            group.changes.last_mut()
        && *prev_at + *prev_len == at
    {
        *prev_len += len;                // inserimento contiguo: si allunga
        return;
    }
    group.changes.push(change);
}
```
]

Disfare un gruppo vuol dire applicare le sue modifiche al contrario, dall'ultima
alla prima, e costruire intanto il gruppo che rifarebbe ciò che si è appena
disfatto. Ogni modifica è annunciata a `follow`, come `Step::Insert` o
`Step::Delete`, prima di toccare il testo: è così che la terza porta sposta ciò
che è ancorato agli offset (@due-porte).

#estratto("buffer/undo.rs")[
```rust
fn apply_inverse<B: BufferTrait>(
    &mut self, text: &mut B, group: Group, follow: &mut dyn FnMut(Step),
) -> Group {
    let mut inverse = Vec::with_capacity(group.changes.len());
    for change in group.changes.iter().rev() {
        match change {
            Change::Inserted { at, len } => {
                // si toglie, ricordando che cosa
                let removed = text.slice(*at, at + len);
                follow(Step::Delete { from: *at, to: at + len });  // prima che il testo si muova
                apply_delete(text, *at, at + len);
                inverse.push(Change::Deleted { at: *at, text: removed });
            }
            Change::Deleted { at, text: content } => {
                let len = content.chars().count();
                follow(Step::Insert { at: *at, len });
                apply_insert(text, *at, content);              // si rimette il testo salvato
                inverse.push(Change::Inserted { at: *at, len });
            }
        }
    }
    Group { changes: inverse, point: /* posizione della prima modifica */ }
}
```
]

`undo` chiude il gruppo aperto, toglie l'ultimo da `done`, lo applica al
contrario e mette l'inverso in `undone`; `redo` fa l'operazione simmetrica.
Restituiscono la posizione in cui riportare il punto.

- #emph[Il confine è pigro.] Chiamare `boundary` a ogni tasto costava un lock
  di scrittura sul buffer anche per i tasti che non modificano nulla (circa 120
  dei 890 ns di un tasto). Ora un comando timbra un'epoca in una variabile del
  thread (`CURRENT`), e il gruppo aperto si chiude alla prima modifica che
  arriva con un'epoca diversa. Le epoche vengono da un contatore globale, così
  due thread non possono confondere le loro.
- #emph[Digitazione.] `joins_previous` è vero se il comando e il precedente sono
  entrambi `self-insert`; la serie continua nello stesso gruppo finché il
  gruppo non ha inserito `AMALGAMATION_LIMIT` (20) caratteri.
- #emph[Macro.] `OneGroup` (RAII, annidabile) blocca il timbro: tutti i
  comandi di una riproduzione finiscono in un gruppo solo.
- #emph[Fuori dai comandi.] Una modifica fatta da Lisp senza un tasto premuto
  usa l'epoca rimasta nel thread, quindi si unisce al gruppo dell'ultimo
  comando; `undo-boundary` chiude il gruppo a mano.
- #emph[Limite.] `DEFAULT_UNDO_LIMIT` è 1 MiB di #emph[testo cancellato] (solo
  le cancellazioni portano testo); oltre, i gruppi più vecchi vengono scartati.
  `set-undo-limit` lo cambia per buffer. Il gruppo più recente non viene mai
  scartato, anche se da solo supera il limite.

== Mark, regione, overlay e testo virtuale <mark-overlay>

Il mark è una posizione con un flag `active`. La regione esiste solo se il mark
è attivo (`region_bounds` la ordina e la limita alla lunghezza del testo), e
ogni modifica la disattiva, come in Emacs. Il flag `rectangle` dice che la
regione si disegna come un rettangolo; il rettangolo tra due posizioni lo
calcola `Rectangle::between_offsets`, in `text/rectangle.rs` (@testo). Gli
#emph[overlay] sono intervalli con una faccia e una categoria (le
corrispondenze di una ricerca, una diagnostica, l'enfasi di una pagina di
manuale); sono, con il testo virtuale e i marcatori, le sole posizioni
conservate che seguono le modifiche: le porte li adattano con
`adjust_for_insert` e `adjust_for_delete`. Nessuna delle due estremità cresce,
e un overlay che si riduce a lunghezza zero viene cancellato.
I #emph[marcatori] (`buffer/markers.rs`) sono posizioni sole, senza faccia, per
id: quelli delle liste di risultati (@risultati) e quelli che il Lisp fa con
`make-marker`. Ciascuno ha un verso, `advances`: un inserimento proprio nella
sua posizione lo spinge dopo il testo inserito, come vogliono i posti dei
risultati, o lo lascia davanti, come vuole la fine dell'output di una shell, con
ciò che si scrive dopo di essa (@mod-eshell). Un marcatore non sparisce con il
testo che lo contiene: finisce dove era la cancellazione, e se ne va solo con
`delete-marker` o con il suo buffer.
Il #emph[testo virtuale] è ancorato a un punto, non a un intervallo, ed è per
questo una tabella a parte: il layout delle righe lo inserisce nel testo
mostrato (`ui/layout.rs`), e un clic su di esso viene riportato alla posizione
vera del buffer. Le primitive sono in `primitives/overlays.rs`,
`primitives/virtual_text.rs` e `primitives/markers.rs`.

== La restrizione <restrizione>

La restrizione (il #emph[narrowing] di Emacs) fa di una parte del buffer
l'unica accessibile: `point-min` e `point-max` diventano le sue estremità, il
punto non ne esce, le porte rifiutano le modifiche fuori di essa e una finestra
non disegna altro. Le posizioni restano quelle del testo intero, come le
contano l'undo, il mark, gli overlay, i marcatori e le cache: la restrizione
cambia dove si può andare, non come si conta. È la scelta di Emacs (BEGV e
ZV), ed è l'unica che non costringe a tradurre ogni posizione conservata
quando si allarga di nuovo.

Lo stato sta sul buffer, `restriction: Option<Restriction>`
(`buffer/restriction.rs`), e sono due marcatori del buffer stesso (@mark-overlay):
le tre porte li spostano con il testo come spostano ogni altro marcatore, senza
codice in più. L'inizio non avanza e la fine sì, così il testo inserito a
una delle due estremità finisce dentro. Il campo è privato: si legge con
`Buffer::begv` e `Buffer::zv`, che lo limitano al testo, e si cambia con
`narrow` e `widen`. `adopt_text` allarga, perché la parte apparteneva al testo
di prima.

Tre punti fanno rispettare la restrizione.

- *Le porte* (@due-porte) rifiutano un inserimento fuori da `[begv, zv]` e una
  cancellazione che ne esce, come rifiutano un buffer in sola lettura, e
  ricordano il perché (`Refusal::Restricted`): la fine del comando dice
  "Text is outside the accessible portion of the buffer". La terza porta
  chiede a `UndoHistory::next_steps` i passi del gruppo prima di applicarlo, li
  confronta con la restrizione come la sposterebbero, e rifiuta il gruppo
  intero se uno esce: un undo a metà lascerebbe il testo in uno stato che
  nessun comando ha mai prodotto. Chi scrive in un buffer da sé --- l'output di
  una shell, una trascrizione --- passa da `Buffer::writable`, che toglie la
  restrizione per la durata della scrittura con `Buffer::widened` e la
  rimette.
- *Il punto* torna dentro alla fine di `with_buffer_mut` e
  `with_current_buffer_mut`, con `Buffer::clamp_point`, e ancora dopo ogni
  comando, prima di `post-command-hook`. Così una primitiva che muove il punto
  senza guardare --- le righe, le parole, i paragrafi --- si ferma alle
  estremità senza saperne nulla, e solo quelle che hanno un significato
  proprio (`point-min`, `beginning-of-buffer`, `goto-char`, `buffer-string`,
  `mark-whole-buffer`) chiedono `begv` e `zv`.
- *Il disegno* passa da `Visibility` (`ui/visibility.rs`): le righe che una
  finestra può disegnare, la colonna da cui parte la prima e quella a cui si
  ferma l'ultima, e serie di righe intere nascoste in mezzo, che sono i fold
  chiusi (@fold). `Layout::compose_shown` compone solo le righe
  visibili, e `Row::cut` taglia la prima e l'ultima come una continuazione di
  riga a capo è tagliata dalla sua (`from`, `to`), con `limit` come ultima
  colonna per il punto. `VisualLines::within` fa lo stesso per le righe a
  capo. Lo scroll conta per #emph[rango] tra le righe visibili
  (`Visibility::rank` e `line_at`): `follow_point`, `C-v`, `C-l` e la rotella
  fanno gli stessi conti di un buffer intero. Con tutte le righe visibili
  (`Visibility::is_whole`) ogni percorso è quello di prima.

`save-restriction` è una macro in `commands.lisp`, come `save-excursion`: tiene
le due estremità in due marcatori, con lo stesso verso di quelli della
restrizione, e la rimette in `unwind-protect`. I numeri di riga, `goto-line` e
`line-number-at-point` contano dall'inizio del buffer, non della parte: una
riga tiene il numero che le dà un compilatore.

Le ricerche passano per la parte sola. La ricerca incrementale cerca tra
`begv` e `zv` (`feature/isearch.rs::scan`) e ci gira intorno
(`Isearch::wrap` riceve le due estremità, non la lunghezza); `query-replace` e
`replace-string` tengono dentro la parte l'inizio e il limite, anche quando la
regione arriva fuori (un mark di prima della restrizione, riattivato), così
le porte non hanno niente da rifiutare. Il conteggio, `occur` e `scan-buffer`
leggono un `Part` (`text/search.rs`): le righe intere in cui la parte comincia
e finisce, con dove cominciano nel testo e la riga di partenza. La scansione
ne scarta le corrispondenze fuori dalla parte e riporta posizioni e righe a
quelle del buffer, perché una riga di `occur` sia tutta e abbia il numero
che il file le dà, e `^` voglia dire l'inizio di una riga come nel testo
intero; chiede al motore, oltre al limite, quante corrispondenze possono stare
nei pezzi di riga fuori, perché quelle scartate non tolgano posto alle altre.
Il conteggio taglia il testo alla fine della parte, come `search_forward` lo
taglia al suo limite: conta ciò che la ricerca trova, non una corrispondenza
che comincia dentro ed esce. Il disegno delle altre corrispondenze lascia
fuori per la stessa ragione quella a cavallo di un'estremità.

`narrow-to-defun` e `narrow-to-page` (`primitives/narrowing.rs`) allargano
prima di cercare, come in Emacs: guardano il buffer intero e restringono con
`narrow`. Una definizione è uno dei blocchi del folding (@mod-folding):
`folds.rs::block_lines` li dà tutti, anche quelli di una riga, con le righe di
inizio e di fine e le posizioni, e `fold-blocks` ne prende i fold, così i due
comandi non possono vedere blocchi diversi. Il blocco si allarga a quelli che
chiudono sulla riga in cui apre e a quelli che aprono sulla riga in cui
chiude, perché una firma su più righe e un `} else {` restino interi. Fra i
blocchi intorno al punto vince il più interno la cui prima riga comincia con
la proprietà `defun-start` del modo, o, senza, il più esterno: il metodo e non
l'`if` in Rust, la forma in cima a un file Lisp. Lontano da ogni blocco, il
seguente, poi il precedente, come fa Emacs con `end-of-defun` e
`beginning-of-defun`. La pagina è il testo fra due corrispondenze di
`page-delimiter` (la proprietà del modo, poi la variabile, poi `^\x0c`),
cercate come le altre in un `Part`; quella prima del punto conta solo se vi
finisce prima o al punto.

Sopra la definizione scelta salgono le righe che le appartengono
(`with_lines_above`): quelle che la proprietà `defun-prefix` riconosce,
attributi e decoratori, anche quando un attributo è una lista su più righe, e
con `INCLUDE-COMMENTS`, o `narrow-to-defun-include-comments`, i commenti. Una
riga è un commento se comincia con un apri-commento della tabella sintattica o
se un commento aperto sopra la attraversa (`context_at`), così le righe interne
di un `/* ... */` contano; una riga vuota ferma la salita. Le righe salite
contano già nella scelta, per i blocchi che cominciano poco sotto il punto:
sull'attributo di una funzione dentro un `mod` vince la funzione. Un blocco
indentato prende la riga seguente se `defun-end` la riconosce alla stessa
profondità della prima: l'`end` di MATLAB, che il folding lascia in vista.
`forward-page` e `backward-page` fanno i passi di Emacs, dentro la parte:
oltre la fine del delimitatore seguente, partendo da un carattere più avanti
all'inizio di una riga, e indietro fino alla fine di quello prima della
pagina, scavalcando quello che finisce proprio al punto; `mark-page` e
`count-lines-page` sono fatti di questi due passi.

== I fold <fold>

Un #emph[fold] nasconde le righe di un blocco sotto la prima, che resta in
vista con un segnaposto ("..." se non se ne dà un altro) dopo il suo testo. È
un intervallo `[start, end)` del buffer, con un flag `closed`, un segnaposto e
una categoria (`buffer/fold.rs`): chiuso, nasconde le righe da quella dopo
`line(start)` fino a `line(end)` compresa. Chi li produce --- il modulo
`folding` (@mod-folding) e `fold-blocks` --- piega dalla fine della prima riga
di un blocco alla fine dell'ultima, così la prima riga resta intera. Il testo
non si tocca: la ricerca, le modifiche e il salvataggio lo vedono tutto.

+ *Una tabella come quella degli overlay.* `FoldTable` sta sul buffer, ordinata
  per inizio, e le tre porte (@due-porte) la adattano con `adjust_for_insert` e
  `adjust_for_delete`, con le regole degli overlay (@mark-overlay): un
  inserimento all'inizio sposta il fold, uno alla fine lo lascia com'è, uno
  dentro lo allunga, e un fold il cui testo è cancellato tutto se ne va; l'undo
  rimette il testo e non il fold. Scrivere alla fine di una riga piegata
  allunga così la riga che si vede, e il fold resta chiuso. Un fold aperto
  resta nella tabella, per essere richiuso: aprire e chiudere cambia un flag.
  `adopt_text` svuota la tabella, come la restrizione.
+ *Righe nascoste, non testo invisibile.* Un fold nasconde righe intere, ed è
  per questo che il disegno non ha dovuto cambiare forma: `Visibility::of`
  aggiunge alle estremità della restrizione le serie di `Buffer::hidden_runs`,
  quando c'è un fold chiuso (`FoldTable::any_closed`), e tutto ciò che conta
  per rango --- lo scroll, `C-v`, i numeri di riga, le righe a capo --- salta
  quelle righe senza saperne nulla. La prima riga del buffer non si nasconde
  mai, l'ultima sì. Due serie che si sovrappongono si fondono, e il segnaposto
  è quello del fold più esterno.
+ *Il segnaposto si aggiunge nel comporre.* `Visibility::shape` taglia una riga
  come la restrizione e le appende il segnaposto della serie che la segue
  (`Row::append`), nella faccia `PLACEHOLDER_FACE`, il commento. Non è testo
  virtuale (@mark-overlay): sarebbe una seconda tabella da tenere al passo con
  la prima, e un segnaposto rimasto indietro dopo una modifica. Un clic sul
  segnaposto cade alla fine della riga, come un clic dopo il suo testo, e il
  punto alla fine della riga si disegna davanti al segnaposto, dove la riga
  finisce: la riga ricorda in `Row::tail` la cella da cui il segnaposto
  comincia, e `line_cell` la dà per la colonna della fine.
+ *Le evidenziazioni seguono le righe disegnate.* Con dei fold chiusi le righe di
  una finestra non sono più consecutive: `DrawnLines` dice quali sono, dalla
  prima della finestra fino a quante ne entrano, e le evidenziazioni ---
  overlay, regione, colorazione, corrispondenze, segni del margine,
  segnalazioni --- guardano quelle invece di un intervallo alto quanto la
  finestra. `Window::row_lines` tiene la riga di ogni rango, perché un clic
  in una finestra senza a capo trovi la riga disegnata lì.
+ *Il punto non sta mai in un fold chiuso.* Chiudere o fare un fold che nasconde
  il punto lo porta alla fine della riga in vista sopra (`Buffer::lift_point`);
  `next-line` e `previous-line` contano per rango e scavalcano le righe
  nascoste. Ciò che porta il punto in un fold per altra via --- `C-f` alla fine
  della riga piegata, `M->`, un undo, un salto --- lo apre: dopo ogni comando,
  accanto a `clamp_point`, `Buffer::reveal_point` apre i fold chiusi che
  nascondono la riga del punto, come la `foldopen` di Vim. Un fold si apre
  quando il punto ci entra, invece di rifiutare il movimento: un movimento
  rifiutato sarebbe un comando che non fa ciò che dice.
+ *La ricerca e la sostituzione li aprono per il tempo che serve.* Durante la
  ricerca il buffer corrente è il minibuffer, e il passo dopo il comando non
  tocca il buffer cercato: `Buffer::reveal_lines` apre i fold chiusi intorno
  alle righe della corrispondenza, e richiude quelli aperti prima che non la
  circondano più; `Isearch::opened_folds` li ricorda da un passo all'altro.
  `Invio` lascia aperti quelli intorno alla corrispondenza su cui si ferma;
  `C-g` richiude tutti quelli che ha aperto, come rimette il punto dove era.
  `query-replace` fa lo stesso per la corrispondenza che offre
  (`show_replace_match`, con `Replace::opened_folds`), e alla fine richiude
  tutto: quello in cui resta il punto lo riapre il passo dopo il comando.
+ *Una visita apre il posto anche quando il fuoco torna indietro.*
  `next-error` e la visita da `occur` lasciano il buffer visitato corrente, e
  il passo dopo il comando basterebbe; un'anteprima rimette il fuoco
  sull'elenco prima che il comando finisca, e `visit_index` apre perciò i fold
  intorno al punto del buffer visitato subito dopo la visita. Il conteggio e
  le righe di `occur` contano anche il testo piegato, come in Emacs.

Le primitive sono in `primitives/folds.rs`, sul modello di quelle degli overlay:
`make-fold` dà un numero che nomina il fold e non si riusa, `folds-at` dà i più
esterni per primi, `folds-in` quelli di un intervallo, di una categoria se la si
dà, e `remove-folds` toglie quelli di una categoria. Chiudere un
fold guarda soltanto quello: `fold-all` costa quanto i blocchi, non il loro
quadrato. `fold-blocks` trova i blocchi in tre modi: le liste tra parentesi
che occupano più righe, con lo scanner delle espressioni bilanciate
(`modes/sexp.rs::lists`, che salta stringhe e commenti), lasciando in vista una
parentesi di chiusura che apre la sua riga; l'indentazione, una riga e quelle
più indentate che la seguono; i titoli, le righe che un'espressione regolare
riconosce all'inizio, la cui profondità è la lunghezza della corrispondenza.

== Le cache del testo <cache-testo>

#ref-table(
  columns: (2.6cm, 1fr, 1fr),
  header: ([Cache], [Che cosa conserva], [Chi la riempie]),
  [`SyntaxCache`], [Gli intervalli colorati di ogni riga e lo stato del lessico (la pila delle regioni aperte) all'inizio di ogni riga, per versione, modo ed edizione delle grammatiche.], [L'evidenziatore, `LINES_PER_TURN` (500) righe per passo, svegliato da `buffer-changed` e `syntax-changed`.],
  [`ScanCache`], [Un punto di ripresa ogni 64 righe per la scansione delle espressioni bilanciate, per versione, modo ed edizione della tabella sintattica.], [Lo scanner preventivo, 500 righe per passo, svegliato dagli stessi argomenti. `forward-sexp`, l'indentazione e `syntax-ppss` la leggono e partono dal punto di ripresa più vicino invece che dall'inizio.],
)

Entrambe sono invalidate dalla riga modificata in giù, dalla stessa chiamata
(`changed`); la colorazione vecchia resta disegnata finché la nuova non la
sostituisce. Una cache che non corrisponde a versione, modo ed edizione
correnti non viene usata: il caso peggiore è una scansione dall'inizio, la
stessa che si farebbe senza cache.

== File su disco <file-su-disco>

`find-file` legge il file, imposta `file_path` e il timbro (`FileStamp`:
istante di modifica e lunghezza, un solo `stat`), e sceglie il modo secondo le
espressioni regolari di `add-auto-mode`. Il file si legge attraverso
`host_of` (@smistamento): `Host::read_stable` ne prende i byte e il timbro, e
`decode` riconosce la codifica (@codifiche) e non fallisce per ciò che
contiene; un file che non si può leggere affatto lo dice nell'area messaggi e
nel log.
Il buffer visita già il file quando `prepare_file_mode` carica l'eventuale
feature della prima regola corrispondente. Una seconda apertura durante il
caricamento ritrova quel buffer. L'apertura imposta il modo prima di
`buffer-created-hook`. Un salvataggio con nome carica la feature dopo aver
aggiornato il percorso, prima di cambiare il modo. La stessa scelta vale
quando la lettura o la scrittura è conclusa sul thread dei comandi.
Le primitive sono in `primitives/files.rs`, e `save-some-buffers` e l'uscita,
che salvano con lo stesso `write_buffer`, in `primitives/quit.rs` (@uscire).
Salvare scrive l'intero testo, nella codifica del buffer, con
`Host::write_checked`, e aggiorna il timbro, altrimenti ogni salvataggio
sembrerebbe la scrittura di qualcun altro. `write_atomically` scrive il testo
in un file nuovo accanto al vecchio (`create_new`, con un nome nascosto che
nessun altro ha), gli dà i permessi del vecchio, lo porta sul disco con
`sync_all` e lo rinomina sul vecchio, un passo che il sistema fa tutto
insieme; poi porta sul disco la directory. Una scrittura che si ferma a metà
lascia dunque il file vecchio, e un errore prima del rename toglie il file
nuovo. Dove un rename cambierebbe che cosa è il file, scrive sul posto, come
`std::fs::write`: attraverso un collegamento simbolico scrive il file a cui
punta, e il collegamento resta; un file con altri nomi (collegamenti fisici),
uno di un altro proprietario o gruppo, e uno in una directory in cui l'editor
non può scrivere si scrivono sul posto, perché un file nuovo non avrebbe gli
altri nomi, sarebbe di chi scrive, o non si potrebbe creare. Ogni
salvataggio, che venga da `save-buffer`, da `save-some-buffers` o da
`write-file`, scrive l'esito, riuscito o fallito, nell'area messaggi e nel
log.

Ciò che chiede il disco è in `host/disk.rs`: `stat` (il timbro e se è una
directory), `try_stamp`, `read`, `read_stable_bytes`, `write_atomically`,
`write_checked` e i loro aiuti, e `remove`, per cui un file che non c'è più è
già tolto. `buffer/disk.rs` tiene ciò che si confronta e si mostra:
`FileStamp`, `OnDisk`, `compare` e i marcatori degli attachment.
`find-file`, `revert-buffer`, i salvataggi, le varianti asincrone e il
controllo del watcher chiedono prima `host_of`; le copie di recupero e la
sessione, file dell'editor e sempre di questa macchina, chiamano `host::disk`
direttamente: `write_recovery` le scrive con `write_atomically`,
`recover-file--adopt` le legge con `read`, `remove_recovery` e
`discard_recovery` le tolgono con `remove`.

Il testo si copia sotto il lock con la sua `version`, si scrive senza
lock, e `mark_written` toglie «modificato» solo se la versione è ancora
quella: una modifica arrivata nel frattempo, da un lavoro o da un callback,
lascia il buffer modificato e la copia di ripristino al suo posto, e il
messaggio lo dice.

I messaggi di routine --- «Opened», «Saving», «Wrote» e le domande su un file
cambiato o che esiste già --- nominano il file con `files::with_short_path`:
relativo alla directory di lavoro quando ci sta dentro e non è la radice, poi
con `~` al posto della home, e con il solo nome quando il messaggio così non
entra in una riga di `frame-width`. «Wrote» va nel log con il percorso
intero. La domanda
di sovrascrittura del salvataggio asincrono, quando si apre, toglie «Saving …»
se è ancora il messaggio dell'area: altrimenti, data la risposta, tornerebbe
a dire un salvataggio che non c'è più.

Prima di copiare il testo, tutti i percorsi di salvataggio manuale chiamano
`files::before_save`: `write_buffer_expected` (anche per le domande di uscita),
`write-file` e `file_io::save_named`. Si prendono dal buffer modo maggiore,
modi minori e percorso; `Modes::hooks_for` copia i callback di
`before-save-hook` in quell'ordine, poi i globali. Ogni funzione gira sul
thread dei comandi con il buffer destinazione corrente, senza lock di buffer,
finestre o registro. Una funzione che cambia il buffer corrente non cambia il
contesto del callback seguente. Il chiamante torna corrente alla fine, se
esiste ancora.

Un attachment `file-io:before-save`, tolto dal distruttore di `SaveHookGuard`,
rifiuta la ricorsione sullo stesso buffer anche prima della prenotazione
asincrona. Dopo ogni callback si ricontrollano identità, nome e percorso:
eliminare, rinominare o cambiare file interrompe il salvataggio. Il primo
errore Lisp interrompe anche gli hook rimasti e viene mostrato e registrato;
le modifiche già fatte restano nel buffer. I normali hook possono continuare
dopo un errore, ma un controllo prima della scrittura deve poterla impedire.
Gli hook si eseguono prima dello snapshot, così anche la pulizia degli spazi
è una modifica visibile e annullabile. Le copie periodiche di recupero non
eseguono Lisp e conservano il testo effettivo.

Scritto il file, gli stessi percorsi chiamano `files::after_save`:
`write_buffer_expected` e `write-file` dopo il messaggio «Wrote», la callback
di `start_save` prima di chiamare AFTER. Fa girare `after-save-hook`
(`AFTER_SAVE_HOOK`) con `run_buffer_hook`, nel buffer salvato e con il nome
che ha dopo `C-x C-w`. Un salvataggio rifiutato, interrotto da
`before-save-hook` o fallito non lo raggiunge, e le copie di recupero non
passano di qui. Due decisioni:

+ *Un errore non annulla nulla.* Il file è già scritto: una funzione che
  fallisce va nel log, le altre girano e AFTER riceve comunque t.
+ *Niente salvataggi dello stesso buffer dall'hook.* Mentre gira, `after_save`
  mette l'attachment `file-io:before-save`, e `before_save` rifiuta il
  salvataggio come ricorsivo. Senza, il percorso sincrono lo rifiuterebbe
  già per la prenotazione ancora presa, ma quello asincrono l'ha resa: un
  hook che salva riscriverebbe il file senza fine. Gli altri buffer si
  salvano.

#figure(
  canvas(height: 2.7cm)[
    #node(1.5cm, 0.75cm, 2.8cm, 1.1cm, [Comando di salvataggio])
    #node(5.5cm, 0.75cm, 3.3cm, 1.1cm, [`before_save` \ callback senza lock], fill: accent.lighten(92%))
    #node(9.7cm, 0.75cm, 2.8cm, 1.1cm, [Snapshot \ testo e versione])
    #node(14.1cm, 0.75cm, 3.4cm, 1.1cm, [Recupero locale \ scrittura controllata])
    #arrow((2.9cm, 0.75cm), (3.85cm, 0.75cm))
    #arrow((7.15cm, 0.75cm), (8.3cm, 0.75cm))
    #arrow((11.1cm, 0.75cm), (12.4cm, 0.75cm))
    #node(5.5cm, 2.05cm, 3.3cm, 0.6cm, [Errore: nessuna scrittura], fill: warm.lighten(90%))
    #arrow((5.5cm, 1.3cm), (5.5cm, 1.75cm), colour: warm)
  ],
  caption: [Preparare un salvataggio. L'ultimo passo gira in un lavoratore per i comandi interattivi; una conferma asincrona di conflitto riprende lo snapshot esistente, senza rieseguire gli hook.],
)

Il #emph[watcher] (`FileWatcher`, ogni `watch-file-interval` secondi, 3 per
default, al massimo 2 controlli contemporanei) guarda i buffer che hanno
`auto-revert-mode` acceso (`AUTO_REVERT_MODE`, @mod-auto-revert) e ne
confronta i timbri: un buffer pulito il cui file è cambiato viene ricaricato con
`adopt_text`, nella codifica che il file ha ora, e fa girare
`after-revert-hook` (vedi sotto); uno modificato, o il cui file è sparito, viene marcato `stale`, e
il salvataggio successivo chiede conferma. L'#emph[autosalvataggio]
(`AutoSaver`, ogni `auto-save-interval`, 30 secondi per default, al massimo 4
buffer per turno; spento da `(setq auto-save nil)`) scrive i buffer modificati
la cui versione è cambiata dall'ultima copia in `#nome#`, nella directory del
cache (`auto-save-directory`); `recover-file` riporta la copia nel buffer.
La versione si registra solo dopo una scrittura riuscita: una fallita si
riprova al turno dopo, e il log lo sente una volta, quando le scritture
cominciano a fallire (`auto_save_failing`). La copia è sempre in UTF-8, la
codifica dell'editor:
`recover-file` la legge così, e il buffer tiene la codifica del suo file.

Quando un buffer ha ripreso il testo del suo file gira `after-revert-hook`
(`AFTER_REVERT_HOOK`, in `primitives/files.rs`), con `run_buffer_hook`: il
buffer corrente, gli hook del modo maggiore, dei modi minori accesi e poi i
globali, senza lock. I percorsi sono tre, e ognuno lo chiama dopo `adopt_text`
e solo se la lettura è riuscita: `reread`, per `revert-buffer` e per la
risposta alla sua domanda; la callback di `start_revert`, per
`revert-buffer-async`; e la callback del controllo del watcher, quando
`store_file_check` risponde che il buffer è stato ricaricato. Le due callback
girano in `run_file_io`, sul thread dei comandi e tra un comando e l'altro,
con l'ambiente: `store_file_check` da sola non lo ha, e per questo risponde
soltanto. `recover-file` non lo fa girare: mette nel buffer la copia di
riserva, non il file. Due decisioni:

+ *Anche per la ricarica del watcher.* È il caso che lo hook serve di più: il
  testo cambia senza un comando, e chi teneva qualcosa ancorato al testo
  vecchio --- overlay, una tabella nei dati del buffer --- non ha altro modo di
  saperlo. Lo hook gira nel buffer ricaricato, che di solito non è quello
  corrente, e il buffer corrente torna com'era.
+ *Un errore non ferma nulla.* A differenza di `before-save-hook`, qui non c'è
  niente da impedire: il testo è già quello del file. Una funzione che
  fallisce va nel log e le altre girano, come per ogni hook di `run_hook`.

I comandi interattivi usano le varianti asincrone in `primitives/file_io.rs`;
la proprietà Lisp `interactive-function` cambia solo `call-interactively`,
lasciando sincrone le funzioni pubbliche esistenti. `editor/file_io.rs`
riserva una chiave per percorso, prima
di avviare un lavoro dedicato: due letture, quattro scritture, due controlli
del watcher e un lavoro di recupero, contati per macchina: questa, e ogni
host remoto per il prefisso della sua chiave `file:NOME` (@remoto-file), così
che un host lento fermi solo i suoi file. Nessuna coda illimitata. Il timeout
`file-io-timeout` (10 secondi) segnala, senza cancellare la syscall o liberare
la riserva. `tick` applica gli esiti sul thread dei comandi; confronta identità
del buffer, percorso e versione. La risposta tardiva non pulisce nuove
modifiche, non sostituisce testo digitato durante una lettura e non seleziona
una finestra che l'utente ha lasciato. Chiudere un buffer in scrittura, o
uscire normalmente, aspetta l'esito.

`disk::try_stamp` distingue solo `NotFound` dagli altri errori. La scrittura
ricontrolla il timbro prima di preparare il temporaneo e subito prima del
rename; la conferma vale per quel timbro e quella versione, non per modifiche
successive. Il controllo usa mtime e lunghezza e non è un lock distribuito:
un altro processo e la cache del filesystem possono ancora correre fra stat
e rename. Gli esiti non verificabili conservano «modificato» e il recupero.

Per default `auto-save-directory` è `app_dir(Cache)/autosave`, attraverso
`paths.rs`. Non si ripiega sulla rete quando la cache non funziona; `nil`
resta una scelta esplicita per le copie accanto al file. Le copie sono in
UTF-8 e precedono anche una scrittura manuale. Un lock fra soli lavoratori
serializza scritture e cancellazioni delle copie; un indice per versione
impedisce che una copia vecchia sovrascriva o cancelli una più recente.
Il watcher e l'autosalvataggio fanno solo snapshot nel turno dell'esecutore:
le operazioni sul disco sono nei loro lavoratori separati. Il rendering legge
le informazioni di I/O da attachment tipizzati del buffer (`buffer/disk.rs`),
senza dipendere dallo stato dell'editor. Restano sincroni esplorazione directory,
completamento nomi file, primitive filesystem e hook Lisp che li chiamano.

`buffer/io_status.rs` conserva cause tipizzate (`FileIssue`: categoria,
`ErrorKind`, codice OS e messaggio) e il resoconto `AutoSaveReport` negli
attachment. Il writer locale registra data UTC, versione, destinazione ed
esito appena termina, conservando l'ultimo successo anche dopo un errore.
Saltare una vecchia versione non aggiorna la data; eliminare la copia dopo
un salvataggio riuscito conserva lo storico e ne annota la rimozione.
I callback tardivi non riscrivono lo stato di recuperi più recenti.
`file-io-status` e `auto-save-status` leggono solo questi dati; `%i` mostra
causa di indisponibilità ed esito/ora dell'ultimo recupero. Uno stallo resta
pendente: non diventa una diagnosi di rete sulla sola base del timeout.

=== Le codifiche <codifiche>

`buffer/coding.rs` dice come i byte di un file sono il suo testo. `Coding` ha
tre valori: `Utf8`; `Utf8WithSignature`, per un file che comincia con i tre
byte `EF BB BF`, che la lettura toglie, perché il buffer non cominci con un
carattere invisibile, e la scrittura rimette; e `Windows1252`, la codifica a un
byte di Windows per le lingue occidentali, in cui si legge ogni file che non è
UTF-8 valido.

Windows-1252 è Latin-1 con caratteri tipografici al posto di quasi tutti i
controlli C1, da `0x80` a `0x9F`: `€`, le virgolette, i trattini. La tabella è
scritta a mano, `HIGH`, perché è solo questo che la distingue da Latin-1. I
cinque byte che la codifica non definisce tengono il controllo C1 che hanno in
Latin-1, come nella tabella WHATWG: così ogni byte ha un carattere suo, la
lettura non fallisce mai, nemmeno su un file binario, e un file letto e
riscritto senza modifiche torna identico byte per byte.

`decode` sceglie la codifica dei byte che l'host ha letto (`host/disk.rs`): la
lettura è della macchina del file, la decodifica di qui. Ne passano
`find-file` (in `new_buffer`), `revert-buffer`, il watcher e
`read-file-to-string`, e `grep--scan` decodifica allo stesso modo, saltando i
file binari (@ricerche). Il buffer ricorda la codifica in `Buffer::coding`, e
`write_buffer` e `write-file` scrivono con `encode`. Un carattere che la
codifica non ha, come `ā` in Windows-1252, fa rifiutare il salvataggio con un
messaggio che lo nomina, e il file resta com'era: scritto come altro, non
tornerebbe. `find-file` dice nell'area messaggi un file letto in
Windows-1252; `buffer-file-coding` dice la codifica del buffer, e
`set-buffer-file-coding` la cambia per il prossimo salvataggio, segnando il
buffer come modificato.

Decisioni:

+ *Windows-1252, e non un rilevatore.* Indovinare la codifica tra molte
  (`chardetng`) può sbagliare, e un errore cambia i byte salvati. Una
  codifica a un byte in cui ogni byte ha il suo carattere non perde nulla
  anche quando non è quella giusta: i caratteri si vedono male, ma il file
  torna com'era. Per chi scrive in una lingua occidentale è quasi sempre
  quella giusta.
+ *Rifiutare, non convertire.* Un salvataggio che passasse in silenzio a UTF-8
  cambierebbe la codifica di un file che altri programmi leggono nella sua.
  Convertire è una scelta, `set-buffer-file-coding`.

== Le decisioni <decisioni-buffer>

+ *La sola lettura sta sul buffer e si controlla alle porte.* Un buffer che
  #emph[presenta] qualcosa --- un elenco di directory, l'elenco delle facce,
  un backtrace --- è la vista di uno stato che sta altrove: scriverci non
  cambia quello stato, fa solo dire allo schermo una cosa falsa. I tasti da
  soli non bastano a proteggerlo: ogni tasto stampabile è legato a
  `self-insert`, e `M-x kill-line` o una riga di Lisp passerebbero comunque.
  Dalle porte invece passa ogni modifica, `undo` e `redo` compresi, dalla
  terza. Il punto si muove liberamente: leggere è lo scopo di un
  buffer in sola lettura.
+ *La sola lettura è un modo minore, e del nucleo.* `Buffer::read_only` chiede
  se `read-only-mode` è tra i modi minori accesi (@modi-minori), e
  `Buffer::set_read_only` lo accende e lo spegne sotto il lock del buffer.
  Lo stato è uno solo: `C-x C-q`, `minor-mode-p`, `C-h M` e l'etichetta `RO`
  della riga di stato dicono la stessa cosa di un file bloccato a mano e di un
  elenco. Il modo lo crea `create_global_env` e non un modulo, perché il
  nucleo protegge trascrizioni e liste di risultati anche senza moduli. In due
  cose non è un modo minore come gli altri. Resta acceso quando cambia il
  modo maggiore (`change_major_mode` lo conserva): un buffer protetto resta
  protetto. E `minor-mode-hook` gira per il comando `read-only-mode` e per
  `minor-mode-on` e `minor-mode-off`, non per `set-buffer-read-only` né per
  il Rust, che lo tolgono e lo rimettono attorno a ogni riscrittura di un
  elenco, spesso con un lock in mano. Scartato: un flag nel buffer accanto al
  modo, due stati da tenere allineati.
+ *I dati appesi vivono quanto il buffer.* Ciò che una funzionalità ricorda
  #emph[di un buffer] --- i risultati di una ricerca mostrati lì, una tabella,
  lo stato di una vista --- sta in `data`, sotto un nome, come
  `Box<dyn Any>`. Uccidere il buffer distrugge la mappa, e ogni valore con il
  suo `Drop`; un `downcast` del tipo sbagliato risponde `None`. Due
  funzionalità appendono i loro dati allo stesso buffer senza sapere l'una
  dell'altra. Scartati: una tabella globale per nome di buffer, sbagliata dopo
  un cambio di nome e ancora lì dopo la chiusura; il testo del buffer, che va
  bene solo per ciò che si mostrerebbe comunque; un puntatore grezzo, che non
  ha distruttore e che con un cast sbagliato è un comportamento indefinito
  invece di un rifiuto.
+ *`adopt_text` sostituisce il testo in un metodo solo.* Sei istruzioni
  sparse nei chiamanti sono sei occasioni di dimenticarne una, e quelle facili
  da dimenticare non si vedono subito: senza la versione l'evidenziatore
  salverebbe i colori del testo vecchio sul testo nuovo, senza svuotare gli
  overlay una diagnostica resterebbe su una riga che si è spostata. Butta via
  undo, mark, overlay e testo virtuale, che descrivono posizioni di un testo
  che non c'è più: disfare verso uno stato che il file non ha mai avuto è
  peggio che non poter disfare. Tiene il modo, il limite dell'undo, e la riga
  e la colonna del punto, perché tornare circa dove si era è lo scopo di
  ricaricare un file che si sta leggendo.
+ *Il flag del rettangolo sta sul mark.* È una proprietà della selezione, non
  del buffer: ogni modifica disattiva il mark, e così chiude anche il modo
  rettangolo, senza una seconda cosa da ricordare di spegnere. Cambia solo ciò
  che si disegna: i comandi dei rettangoli lavorano da punto e mark in ogni
  caso.
+ *Gli overlay seguono le modifiche, alle porte.* Le regole di un modo sono
  espressioni regolari sul testo: dicono «una parola di questa lista è una
  parola chiave», non «#emph[questo] tratto, per qualcosa che è successo». Per
  dire la seconda cosa ci sono gli overlay, che quindi devono seguire il
  testo: le porte chiamano `adjust_for_insert` e `adjust_for_delete`, come per
  l'undo e la versione. Una posizione che si sposta senza i suoi overlay è
  un'evidenziazione sulle parole sbagliate, minuti dopo, senza niente che dica
  perché.
+ *La tabella degli overlay è ordinata per inizio.* Una modifica sposta gli
  overlay che stanno dopo di lei: con l'ordine sono una ricerca binaria e una
  coda, invece di tutta la tabella. Le due regole di aggiustamento sono
  monotone, quindi l'ordine sopravvive e non si ricostruisce mai. Il caso più
  comune, una modifica dopo l'ultimo overlay, costa un confronto con
  `furthest_end`.
+ *Nessuna estremità di un overlay cresce.* `start` si sposta quando
  l'inserimento è prima o proprio lì, `end` solo quando è strettamente prima:
  un testo inserito all'inizio o alla fine resta fuori, uno inserito dentro
  entra a farne parte. Una corrispondenza evidenziata resta esattamente il
  testo che corrispondeva, qualunque cosa si scriva accanto.
+ *Il testo virtuale è un punto, in una tabella sua.* Non è un overlay: un
  overlay colora caratteri che ci sono, e uno senza larghezza viene
  cancellato. Non è nemmeno testo inserito davvero: il buffer risulterebbe
  modificato, l'undo si riempirebbe di cose mai scritte e il salvataggio le
  scriverebbe nel file. È una posizione che si sposta con il testo e non
  sparisce mai. La tabella non sa a che cosa serve: suggerimenti, anteprime e
  il resto sono categorie scelte da chi li produce.
+ *Due cache, perché due lessici.* La grammatica decide che aspetto ha il
  testo, e il suo stato è la pila delle regioni aperte; la tabella sintattica
  decide che cosa significa --- dove sono stringhe, commenti e liste --- e il
  suo stato è un `Resume`. `forward-sexp`, l'indentazione, `syntax-ppss` ed
  electric-pair leggono la seconda, e nessuno di loro si può servire dalla
  prima (@modi).
+ *La colorazione tiene uno stato per riga, la scansione un punto ogni 64
  righe.* Quasi ogni riga di quasi ogni file comincia nello stesso stato
  vuoto, e gli stati della colorazione, internati, costano poco. Uno stato
  della scansione contiene invece le #emph[posizioni] delle liste aperte, così
  due righe alla stessa profondità hanno stati diversi e internarli non
  risparmia nulla. Un punto di ripresa ogni 64 righe costa un sessantaquattresimo
  della memoria, e una risposta al più 64 righe di scansione.
+ *Le cache stanno sul buffer.* Ciò che le invalida è una modifica, e le
  modifiche passano dalle porte; ciò che descrivono è un testo, a cui non
  devono sopravvivere. Una tabella a parte nell'editor andrebbe ripulita a
  ogni chiusura di un buffer, e sarebbe sbagliata, invece che assente, il
  giorno in cui non lo fosse.
+ *Chi legge la cache della scansione non la scrive.* La riempie solo lo
  scanner preventivo, e i movimenti la leggono con il lock di lettura che
  hanno già. Riempirla leggendo vorrebbe dire prendere il lock di scrittura del
  buffer sul percorso di un tasto, nel mezzo della valutazione di Lisp, per
  far funzionare una cache. Il prezzo: un file appena aperto si scandisce
  dall'inizio finché lo scanner preventivo non l'ha percorso.
+ *Una modifica tiene ciò che sta sopra.* Una modifica alla riga L non cambia
  il testo prima di L: i punti di ripresa e gli stati che entrano nelle righe
  fino a L restano esatti, e si scarta solo da L in giù, senza dover contare
  le righe aggiunte o tolte.
+ *Il colore vecchio resta disegnato.* Dopo una modifica nulla di ciò che sta
  sotto è più affidabile, ma gli intervalli restano e si disegnano finché
  l'evidenziatore non li sostituisce. Cancellarli farebbe passare il resto del
  file al testo semplice a ogni tasto, che è molto peggio di qualche
  millisecondo di colore un po' sbagliato.
+ *La versione non basta.* Un cambio di modo, o una regola aggiunta alla
  grammatica di un modo, non tocca il testo. Per questo le due cache ricordano
  anche il modo e l'edizione della grammatica o della tabella con cui sono
  state calcolate, e una cache che ne descrive un'altra ricomincia
  dall'inizio. Così resta fuori dal lessico anche lo stato di un'altra
  grammatica, che nomina le regioni con il loro posto in quella.
+ *La colorazione non si risincronizza.* Dopo una modifica si ricalcola fino
  alla fine del file, invece di fermarsi dove lo stato calcolato torna uguale
  a quello di prima. Fermarsi lì costerebbe le righe fino alla convergenza
  invece del resto del file, ma richiede di tenere gli stati della
  generazione precedente e di contare di quante righe la modifica ha spostato
  il resto: senza quel conto si confronterebbero le righe sbagliate. Il lavoro
  a passi limitati tiene comunque l'editor reattivo, e la risincronizzazione
  riguarda quanto lavoro c'è in tutto: si aggiunge se le misure la chiedono.
+ *Undo ha una porta sua.* Rifare la storia non deve registrarsi come storia
  nuova, quindi `undo` e `redo` non passano dalle due porte, che registrano:
  la storia applica le modifiche con `apply_insert` e `apply_delete`, sotto lo
  strato che registra, e non c'è un flag da ricordare. Tutto il resto delle
  porte lo fa la terza, `edits::replay`: la sola lettura, overlay e testo
  virtuale annunciati passo per passo con `Step`, il mark, `changed`.
+ *Il testo da rifare si cattura disfacendo.* Disfare un inserimento toglie il
  testo e lo ricorda nel gruppo inverso, invece di conservarlo prima per un
  `redo` che può non venire mai.
+ *Una macro è un gruppo solo.* Rieseguire una macro passa ogni comando per la
  via normale, e lascerebbe cinquanta gruppi dietro una macro di cinquanta
  comandi: chi la esegue non vuole disfarne un cinquantesimo. `OneGroup` tiene
  fermo il timbro per tutta la riproduzione, e la regola che c'è già --- un
  gruppo si chiude alla prima modifica sotto un altro timbro --- fa il resto.
+ *Il file si riconosce da un timbro, non da un hash.* La domanda «il file è
  cambiato?» si fa per ogni buffer aperto, ogni pochi secondi. Un hash
  risponde esattamente ma legge tutto il file; un timbro --- istante di
  modifica e lunghezza --- risponde con un solo `stat`. Sfugge una scrittura
  che cada nella granularità del filesystem e lasci identica la lunghezza: il
  buffer resta vecchio fino al cambiamento successivo, senza danni.
+ *Il timbro si confronta per differenza, non per «più recente».* Gli istanti
  tornano indietro nell'uso normale: `git checkout` rimette istanti vecchi,
  `touch -d` scrive quello che gli si dice, un filesystem di rete non è
  d'accordo con l'orologio locale. «Diverso da ciò che ho registrato» è una
  domanda a cui il filesystem risponde; «più recente del mio» è una domanda su
  due orologi. Il timbro si registra anche a ogni scrittura dell'editor,
  altrimenti ogni salvataggio sembrerebbe la scrittura di qualcun altro.
+ *`stale` è un flag, non una domanda.* Il momento in cui fermare la
  sovrascrittura del lavoro di un altro è il salvataggio, non l'istante in cui
  il cambiamento si nota: il watcher marca il buffer, e il salvataggio
  successivo chiede.
+ *L'autosalvataggio confronta versioni.* «Modificato» resta vero dal primo
  tasto fino al salvataggio, quindi un lavoro che scrivesse a ogni turno ogni
  buffer modificato riscriverebbe per sempre un buffer fermo. La versione si
  muove solo quando si muove il testo: `auto_saved_at` la ricorda, e la
  domanda «c'è qualcosa da scrivere?» diventa un confronto tra due numeri. Un
  editor lasciato aperto di notte non costa nulla.
+ *Un messaggio di routine sta in una riga.* Da quando l'area messaggi va a
  capo (@area-messaggi), un percorso lungo toglieva una riga alle finestre a
  ogni apertura e a ogni salvataggio, e le faceva saltare. Il percorso breve
  basta a riconoscere il file, e il nome, l'ultima risorsa, si legge intero.

// ===========================================================================
= Il testo: ricerca, sostituzione, kill ring, rettangoli, liste di risultati e riempimento <testo>
// ===========================================================================

La directory `core/src/text/` raccoglie ciò che si può calcolare su un testo
senza sapere che cosa sia un editor. Il criterio di ammissione è scritto in
`text/mod.rs`: un file sta qui se lo potrebbe usare un programma che non è un
editor. In pratica nessun file della directory importa `editor` o `lisp`, e
nessuno riceve un `Buffer`: ricevono un `BufferTrait` (o una `&str`), cioè
qualcosa che sa dare caratteri per posizione, e nient'altro. Niente punto,
mark, undo, lock o finestre.

#ref-table(
  columns: (3.4cm, 1fr, 4.2cm),
  header: ([File], [Che cosa contiene], [Chi lo guida]),
  [`search.rs`], [`Pattern` (che cosa cercare) con `search_forward`, `search_backward` e `scan`; le espressioni compilate di `string-match` (`compiled`).], [`feature/isearch.rs`, `editor/replace.rs`, `primitives/isearch.rs`, `primitives/occur.rs`, `primitives/scan.rs`, `primitives/match_data.rs`],
  [`isearch.rs`], [La sessione di ricerca incrementale: `Isearch` e `Direction`.], [`feature/isearch.rs`, `primitives/isearch.rs`],
  [`replace.rs`], [La sessione di sostituzione, `Replace`, con `Casing` ed `expand_replacement`.], [`editor/replace.rs`],
  [`kill_ring.rs`], [`KillRing`: un anello di stringhe con la regola di rotazione e di accodamento.], [`managers/kill_yank.rs` (`KillYank`)],
  [`rectangle.rs`], [`Rectangle` e `Span`: l'aritmetica di due angoli e delle righe tra loro.], [`primitives/rectangle.rs`, `ui/compose.rs`],
  [`results.rs`], [`Entry` e `Results`: una lista di posti e un cursore che la percorre.], [`primitives/occur.rs`, `primitives/results.rs`, `primitives/scan.rs`, `editor/results.rs`],
  [`fill.rs`], [Il riempimento: `Measure`, `lay_out`, `comment_prefix`, `break_at` (@riempimento).], [`primitives/fill.rs`],
  [`positions.rs`], [Riga e colonna di una posizione, con la colonna in caratteri, in unità UTF-16 o in byte UTF-8: `Unit`, `line_column`, `position` (@posizioni-unita).], [`primitives/movement.rs`],
)

Le sessioni (`Isearch`, `Replace`) tengono lo #emph[stato] di una ricerca o di
una sostituzione tra un tasto e l'altro. Chi le guida le conserva in `Runtime`
e chiama un metodo per ogni risposta dell'utente; la sessione conosce il
buffer solo per nome (@decisioni-testo).

== Posizioni: sempre caratteri

Tutte le posizioni del modulo sono offset in #emph[caratteri], come il punto, il
mark e la storia dell'undo. Il motore delle espressioni regolari (`regex`)
lavora invece in #emph[byte] su una `&str`. La conversione avviene in un posto
solo: `char_to_byte` all'ingresso e `to_match` (che usa `byte_to_char`)
all'uscita. Un errore di conversione non si vede su testo ASCII e rompe il
primo carattere accentato, per questo non è ripetuta nei chiamanti.

#canvas(height: 3.0cm)[
  #node(2.6cm, 0.5cm, 4.2cm, 0.6cm, [`"città sì"`: 9 caratteri], fill: paper)
  #node(2.6cm, 2.4cm, 4.2cm, 0.6cm, [la stessa stringa: 11 byte], fill: paper)
  #note(1.4cm, 1.3cm)[`à` e `ì` occupano 2 byte ciascuna]
  #node(11.0cm, 0.5cm, 5.6cm, 0.6cm, [caratteri: punto, mark, `Match`, `Found`])
  #node(11.0cm, 2.4cm, 5.6cm, 0.6cm, [byte: `regex::captures_at`])
  #arrow((9.6cm, 0.85cm), (9.6cm, 2.05cm), label: [`char_to_byte`], label-dx: -62pt, label-dy: -4pt)
  #arrow((12.4cm, 2.05cm), (12.4cm, 0.85cm), label: [`to_match`], label-dx: 6pt, label-dy: -4pt)
]

== Righe e colonne in altre unità <posizioni-unita>

Un programma fuori dall'editor può contare le colonne in un'altra unità: in
byte UTF-8, o in unità UTF-16, dove un carattere fuori dal piano multilingue di
base ne occupa due. `text/positions.rs` converte in un posto solo, come
`char_to_byte` fa per le espressioni: `line_column` dà riga e colonna di una
posizione, con la colonna nell'unità chiesta (`Unit::Char`, `Unit::Utf16`,
`Unit::Utf8`), e `position` fa il contrario. Le righe contano da 0, come in
`BufferTrait`; le primitive `position-to-line-column` e
`line-column-to-position` le contano da 1, come `goto-line`.

La riga viene dall'indice delle righe del testo (`cursor_1d_to_2d`,
`cursor_2d_to_1d`): una conversione costa la lunghezza della riga fino alla
colonna, non quella del testo. Per `Unit::Char` non c'è niente da misurare, e
la conversione è quella di `BufferTrait`.

`string_line_column` fa la stessa misura su una stringa che non sta in un
testo: quanti a capo contiene e la colonna della sua fine, contata dall'ultimo
a capo, o dall'inizio se non ne ha. È ciò che `line_column` darebbe per la fine
di un testo fatto solo di quella stringa, e serve a chi deve sapere dove arriva
un testo prima di metterlo o dopo averlo tolto. Costa un giro sulla stringa;
la primitiva `string-line-column` lo fa in Rust perché in Lisp sarebbe un giro
per carattere. Righe e colonna sono un conto, non un luogo: partono da 0 anche
in Lisp.

#ref-table(
  columns: (5.2cm, 1fr, 1fr, 1fr),
  header: ([Carattere], [`Unit::Char`], [`Unit::Utf16`], [`Unit::Utf8`]),
  [`a`, U+0061], [1], [1], [1],
  [`è`, U+00E8], [1], [1], [2],
  [`€`, U+20AC], [1], [1], [3],
  [una faccina, U+1F600], [1], [2], [4],
)

== `Pattern`: che cosa cercare <ricerca>

#estratto("text/search.rs")[
```rust
pub enum Pattern {
    Literal { chars: Vec<char>, fold: bool },   // confronto carattere per carattere
    Regex(Regex),                               // compilata una volta sola
}
pub fn new(source: &str, regexp: bool, fold: bool) -> Result<Self, String> {
    if source.is_empty() {
        return Err("Searching for the empty string would never finish".into());
    }
    if regexp {
        RegexBuilder::new(source).case_insensitive(fold).multi_line(true)
            .build().map(Pattern::Regex).map_err(|why| format!("Invalid regexp: {why}"))
    } else {
        Ok(Pattern::Literal { chars: source.chars().collect(), fold })
    }
}
```
]

Tre decisioni stanno in questa funzione:

- #emph[Il modello vuoto è rifiutato.] Troverebbe una corrispondenza in ogni
  posizione: una ricerca non si muoverebbe mai e una sostituzione non
  finirebbe. Rifiutandolo qui nessun chiamante deve ricordarsi il controllo.
  Un'espressione che #emph[può] corrispondere al vuoto (`x*`) resta invece
  ammessa, ed è compito di chi cicla scavalcare le corrispondenze vuote
  (`Match::is_empty`): la sostituzione riprende un carattere dopo, come in
  Emacs, e `x*` sostituito da `-` in `abc` dà `-a-b-c-`.
- #emph[`multi_line(true)`]: `^` e `$` indicano inizio e fine di #emph[riga],
  come si aspetta chi scrive un'espressione in un editor. Senza, `^;;`
  troverebbe al massimo una corrispondenza in tutto il buffer.
- #emph[`fold`] arriva dal chiamante, che lo legge dalla variabile Lisp
  `case-fold-search` (non legata = vero). Per i letterali il confronto
  ignora le maiuscole con `chars_equal`, che confronta le forme minuscole dei
  due caratteri.

=== `search_forward` e `search_backward`

`search_forward(text, from, limit)` restituisce la prima corrispondenza che
#emph[comincia] in `from` o dopo e #emph[finisce] entro `limit`. Il limite è
ciò che confina una sostituzione alla regione: il chiamante passa la fine
della regione invece di quella del buffer.

- #emph[Letterale]: prova ogni inizio da `from` a `limit - len` con
  `matches_at`, che legge i caratteri uno per uno con `BufferTrait::at`. Non
  alloca nulla: un passaggio, nessuna copia.
- #emph[Espressione]: copia il buffer #emph[fino al limite] in una `String`
  (il motore vuole una `&str`), converte `from` in byte e chiama
  `captures_at`. Si usa `captures_at` e non una fetta che comincia in `from`
  perché la ricerca deve vedere ciò che precede il punto di partenza:
  altrimenti ogni ripresa sembrerebbe l'inizio di una riga per `^`. La fetta
  finisce invece al limite, come in Emacs una ricerca con BOUND: `a+` trova
  l'`aa` di una regione che finisce dentro `aaaa`, e lì `$` e `\b` vedono il
  limite come la fine del testo.

`search_backward(text, to, floor)` cerca l'ultima corrispondenza che finisce
entro `to` e comincia da `floor` in poi. Per i letterali prova gli inizi
all'indietro. Per le espressioni il motore sa cercare solo in avanti, quindi
cammina tutte le corrispondenze da `floor` e tiene l'ultima, su una sola copia
del testo fino a `to` e in un solo passaggio; gli offset di quella tenuta
diventano caratteri alla fine. Prima ogni passo era una `search_forward`, che
ricopiava il buffer, e su 120 000 caratteri con 40 000 corrispondenze la
ricerca chiedeva 123 secondi nella build di debug; ora 0,03.

#estratto("text/search.rs")[
```rust
let haystack = text.slice(0, to);
let mut at = char_to_byte(&haystack, floor)?;
let mut best = None;
while at <= haystack.len() {
    let Some(captures) = regex.captures_at(&haystack, at) else { break };
    let whole = captures.get(0).expect("a capture set has a group zero");
    at = if whole.is_empty() { /* un carattere dopo */ } else { whole.end() };
    best = Some(captures);
}
best.map(|captures| to_match(&haystack, &captures))
```
]

=== `scan`: tutte le corrispondenze in un passaggio

Occur, grep e la lettura dell'output di un compilatore vogliono #emph[tutte]
le corrispondenze, con riga, colonna e testo della riga. Chiamare
`search_forward` in un ciclo costerebbe una copia del buffer per corrispondenza.
`Pattern::scan(haystack, limit)` lavora su una `&str` già pronta e fa un
passaggio solo, grazie a un `Cursor` che avanza sempre in avanti e conta
caratteri e righe man mano:

#estratto("text/search.rs")[
```rust
struct Cursor<'a> {
    haystack: &'a str, byte: usize, chars: usize, line: usize, line_start: usize,
    column: usize,
}
fn advance_to(&mut self, byte: usize) {          // byte >= self.byte, sempre
    for (at, c) in self.haystack[self.byte..byte].char_indices() {
        self.chars += 1;
        if c == '\n' {
            self.line += 1; self.line_start = self.byte + at + c.len_utf8(); self.column = 0;
        } else {
            self.column += 1;
        }
    }
    self.byte = byte;
}
```
]

Per ogni corrispondenza (in byte, da `next_match`) `scan` porta il cursore al
suo inizio, legge riga e colonna, prende il testo della riga (memorizzato, così
venti corrispondenze sulla stessa riga non la ricostruiscono venti volte) e
converte inizio e fine in caratteri. Poi riprende dalla fine della
corrispondenza, o un carattere dopo se era vuota. Il risultato è una `Scan`:
il vettore dei `Found` e `truncated`, vero se si è fermata per `limit`. Anche
la colonna è contata man mano che il cursore avanza, e non dall'inizio della
riga a ogni corrispondenza. Resta però che ogni `Found` porta una copia della
sua riga (`line_text`): una riga lunghissima con molte corrispondenze costa la
sua lunghezza per ognuna, in tempo e in memoria.

#ref-table(
  columns: (2.6cm, 1fr),
  header: ([Campo di `Found`], [Significato]),
  [`start`, `end`], [Offset in caratteri nell'intero testo.],
  [`line`], [Riga di inizio, contata da 1 (la numerazione di `goto-line`).],
  [`column`], [Colonna in caratteri, contata da 0 (come `current-column`).],
  [`line_text`], [La riga intera senza `\n`: mostrarla non richiede di rileggere il testo.],
  [`groups`], [Ciò che ha catturato ogni gruppo, 0 = l'intera corrispondenza; vuoto per un letterale.],
)

`in_line()` ed `end_in_line()` danno la posizione della corrispondenza dentro
`line_text`, che è ciò che serve a una vista per evidenziarla.

=== Le espressioni di `string-match`

`string-match` e `string-match-p` non costruiscono un `Pattern`: chiedono a
`compiled(pattern)` l'espressione già compilata. Ogni thread tiene la sua
tabella, dalla sorgente all'espressione (`Arc<Regex>`), e la svuota tutta
quando arriva a `CACHE_LIMIT`, 512 voci.

== La sessione di ricerca incrementale: `Isearch` <isearch>

La parte di interfaccia è descritta nel @minibuffer: `C-s` apre il prompt in
`isearch-mode` e il `post-command-hook` di quel modo chiama `isearch-update`
dopo ogni comando. Qui interessa lo stato che passa da un tasto all'altro.

#estratto("text/isearch.rs")[
```rust
pub struct Isearch {
    pub buffer: String,          // il buffer cercato (il corrente è il minibuffer)
    pub origin: usize,           // dove era il punto: ripristinato da C-g
    pub direction: Direction,    // Forward | Backward
    pub regexp: bool,
    pub from: usize,             // da dove parte la prossima scansione
    pub found: Option<Match>,    // la corrispondenza mostrata
    pub pattern: Option<Pattern>, // il modello compilato: le altre corrispondenze
    pub failing: bool,           // l'ultima scansione non ha trovato nulla
    pub wrapped: bool,           // la ricerca ha fatto il giro
    pub counting: Option<Counting>, // il conteggio delle corrispondenze
}
```
]

Il campo chiave è `from`. Scrivere un carattere #emph[non] lo sposta: allungare
il modello rifà la ricerca dallo stesso punto, quindi la corrispondenza cresce
dove l'utente sta guardando. Solo la ripetizione lo sposta.

#canvas(height: 5.6cm)[
  #node(2.2cm, 0.6cm, 3.2cm, 0.65cm, [carattere / `BS`])
  #node(2.2cm, 2.2cm, 3.2cm, 0.65cm, [`C-s` / `C-r`])
  #node(8.4cm, 2.2cm, 5.0cm, 0.65cm, [`repeat`: gira, `advance` o `wrap`], fill: paper)
  #node(8.4cm, 4.2cm, 6.4cm, 1.0cm, [`isearch-update`: modello da `*Minibuffer*`,\ `Pattern::new`, ricerca da `from`])
  #node(14.6cm, 4.2cm, 3.4cm, 1.0cm, [trovato: `show`\ altrimenti `failing`], fill: paper)
  #arrow((3.0cm, 0.93cm), (5.5cm, 3.65cm))
  #arrow((3.8cm, 2.2cm), (5.8cm, 2.2cm))
  #arrow((8.4cm, 2.55cm), (8.4cm, 3.65cm), label: [poi il hook], label-dx: 30pt, label-dy: -2pt)
  #arrow((11.65cm, 4.2cm), (12.85cm, 4.2cm))
  #note(10.6cm, 0.5cm)[ogni comando eseguito nel prompt (un carattere,\ un `BS`, un `C-s`) fa scattare `post-command-hook`,\ che chiama `isearch-update`]
]

Le regole dei metodi, tutte prese dal comportamento di Emacs:

- `advance()` sposta `from` a `found.start + 1` andando avanti (a
  `found.end - 1` andando indietro), non alla fine della corrispondenza: così
  anche le corrispondenze sovrapposte sono raggiungibili. Ripetere la ricerca
  di `aa` in `aaa` trova anche quella che comincia in 1.
- `wrap(len)` riparte dall'altro capo del buffer e imposta `wrapped`. Viene
  chiamato solo quando si ripete una ricerca che sta #emph[già] fallendo: il
  primo `C-s` a vuoto mostra «Failing I-search», il secondo è la decisione di
  fare il giro.
- Cambiare direzione non avanza: `from` diventa l'inizio (o la fine) della
  corrispondenza corrente, perché `C-s C-r` deve ripercorrere le stesse
  corrispondenze senza saltarne una.
- `report(pattern)` compone il testo per l'area dei messaggi: il conteggio
  (`count_label`, sotto), `[Failing ][Wrapped ]` seguito da `I-search`,
  `I-search backward`, `Regexp I-search` o `Regexp I-search backward`, poi
  `: ` e il modello.

`isearch-update` gestisce anche i casi limite. Con il prompt vuoto riporta il
punto a `origin` e toglie il mark. Un'espressione che non si compila (`[a-` è
a metà di `[a-z]`) è trattata come una ricerca fallita, non come un errore:
il carattere successivo la renderà valida. Quando trova, `show` mette il punto
sull'estremità lontana della corrispondenza e il mark su quella vicina, così la
corrispondenza è la regione e la disegna lo stesso codice che disegna una
selezione. `isearch-exit` (Invio) lascia il punto sulla corrispondenza e mette
il mark, disattivato, dove la ricerca è cominciata, come Emacs, così `C-x C-x`
ci torna; `isearch-abort` (`C-g`, `ESC`) riporta il punto a `origin`.

=== Il conteggio delle corrispondenze <conteggio>

Il prompt dice a quale corrispondenza è la ricerca e quante sono nel buffer,
come `3/17 I-search: foo`. Un `Counting` dice di quale modello, così come è
stato scritto, e di quale versione del buffer è il conteggio, e lo contiene,
quando è fatto, in un `Arc<OnceLock<MatchCount>>`: l'inizio di ogni
corrispondenza, in ordine, fino a `COUNT_LIMIT` (100 000), e se ce n'erano
altre. `count_label` ne ricava l'etichetta: l'indice è quante corrispondenze
cominciano prima di quella mostrata o con lei (`partition_point`), `?` quando
non ne è mostrata nessuna o quando sta oltre l'ultima contata di un
conteggio troncato, `+` dopo il totale di un conteggio troncato, `0/0`
quando non ce n'è nessuna; nulla finché il conteggio non è fatto.

`isearch-update` chiede un conteggio nuovo (`count`, in
`primitives/isearch.rs`) quando il modello o la versione del buffer non sono
più quelli del `Counting`; una ripetizione con `C-s` non conta di nuovo, e
cambia solo l'indice. Le corrispondenze le trova `Pattern::starts`, che
scorre il testo una volta come `Pattern::scan` e tiene solo gli inizi, in
caratteri. Il buffer si copia sotto il suo lock e si conta a lock reso.

- In un buffer di `COUNT_AT_ONCE` caratteri o meno, un milione, si conta
  subito, nel comando, e il conteggio è nel messaggio che il tasto scrive.
- In uno più grande si conta su un thread dedicato, `isearch-count`
  (`spawn_work`, @thread-dedicati). Il thread copia il testo, rinuncia se la
  versione non è più quella chiesta, conta controllando a ogni
  corrispondenza lo `Stop`, riempie l'`OnceLock` e chiede una callback dovuta
  (@callback-dovute): `isearch--count-arrived`, che sul thread dei comandi
  riscrive il messaggio della ricerca con il conteggio. Un conteggio nuovo
  avviato con lo stesso nome ferma il precedente, e la callback di quello si
  scarta perché il suo lavoro non parla più per il nome (`is_latest`); la
  chiusura della ricerca lo ferma con `cancel_named`.

Le decisioni:

+ *Il risultato nella sessione, il messaggio su chiamata.* `isearch-update`
  prende la sessione da `Runtime` e la rimette alla fine: un thread che
  scrivesse lì il suo risultato in quel momento non la troverebbe. Con
  l'`OnceLock` condiviso il risultato non si perde, chiunque tenga la
  sessione, e il messaggio lo riscrive una callback, che gira tra un comando
  e l'altro e trova la sessione al suo posto. Scartato: scrivere il messaggio
  dal thread, che lo farebbe con una sessione che può non esserci, e con un
  modello che nel frattempo può essere cambiato.
+ *Subito nei buffer piccoli.* Un thread per ogni tasto in un file di poche
  righe costerebbe più del conteggio, e il prompt mostrerebbe a ogni tasto un
  messaggio senza conteggio seguito, un attimo dopo, da quello con: il testo
  del prompt salterebbe avanti e indietro. Un milione di caratteri si conta
  in pochi millisecondi.
+ *Le corrispondenze contate non si sovrappongono.* Il conteggio è quello di
  `scan`, come `occur`; la ricerca invece si ferma anche sulle
  sovrapposizioni (`advance`). Nei rari casi in cui le due cose divergono,
  l'indice è quello dell'ultima corrispondenza contata che comincia prima;
  lo dice il manpage `searching`.
+ *Un tetto al conteggio.* Un modello che corrisponde a ogni carattere di un
  file grande terrebbe in memoria un inizio per carattere; 100 000 è più di
  quanto un numero nel prompt possa dire a chi lo legge.

== La sessione di sostituzione: `Replace` <sostituzione>

`replace-string`, `replace-regexp` e `query-replace` creano una `Replace` con
`begin_replace` (`editor/replace.rs`). Il campo d'azione è la regione se il mark
è attivo, altrimenti dal punto alla fine del buffer: `origin` e `limit` sono i
due estremi. Poi `seek` cerca la prima corrispondenza e un overlay della
categoria `replace-match` la evidenzia.

#estratto("text/replace.rs")[
```rust
pub struct Replace {
    pub buffer: String, pub pattern: Pattern,
    pub replacement: String,     // il modello, con \1 \& ancora dentro
    pub origin: usize, pub from: usize,
    pub limit: usize,            // spostato da ogni sostituzione
    pub found: Option<Match>, pub replaced: usize,
    pub history: Vec<Step>,      // da dove partiva ogni sostituzione accettata
    pub preserve_case: bool, pub done: bool,
}
```
]

Chi la guida chiama un verbo per ogni risposta. La vista predefinita
(`default_view` in `primitives/replace.rs`) installa una keymap transitoria con
cinque tasti: `y` (`replace-this`), `n` (`replace-skip`), `!` (`replace-rest`),
`^` (`replace-back`, che usa `unaccept` e l'undo del buffer) e `q`
(`replace-done`). La keymap è di tipo `OnUnbound::Release`: qualunque altro
tasto toglie la domanda e poi fa ciò che fa di solito, e dopo di lui la
sessione si chiude e la corrispondenza non è più evidenziata: la mappa ha come
`owner` `REPLACE_QUESTION`, e `handle_key_event`, dopo ogni tasto, chiude una
sostituzione che l'ha chiesta e non la vede più. Una vista scritta in Lisp non
usa quella mappa, e chiude la sessione da sé. Un'interfaccia
grafica userebbe pulsanti; nessuna delle due si esprime come un ciclo che
legge una risposta.

#ref-table(
  columns: (3.0cm, 1fr),
  header: ([Verbo], [Effetto sulla sessione]),
  [`seek(text)`], [`found = search_forward(text, from, limit)`; se non trova nulla, `done = true`.],
  [`accept(new_len)`], [La corrispondenza è stata sostituita da `new_len` caratteri. Registra `Step { from: start, limit }` in `history`; sposta `limit` della differenza di lunghezza; riprende da `start + new_len`, o da `start + new_len + 1` se la corrispondenza era vuota, come in Emacs. Incrementa `replaced`.],
  [`decline()`], [Salta la corrispondenza: riprende dalla sua fine, o un carattere dopo se era vuota.],
  [`unaccept()`], [Riprende l'ultimo `Step`: `from` e `limit` tornano com'erano, `replaced` cala. Il testo lo rimette a posto il chiamante con l'undo del buffer, perché la sessione non sa nulla dei buffer.],
)

Il limite si sposta perché una sostituzione più lunga o più corta sposta tutto
ciò che segue, compresa la fine della regione. Senza questo aggiornamento una
sostituzione confinata alla regione ne uscirebbe, o si fermerebbe prima. La
`history` serve a tornare indietro: dopo una sostituzione di lunghezza diversa
il testo da solo non dice più dove era cominciata.

#canvas(height: 2.9cm)[
  #node(1.6cm, 0.6cm, 2.6cm, 0.65cm, [`begin_replace`])
  #node(5.6cm, 0.6cm, 2.6cm, 0.65cm, [`seek`], fill: paper)
  #node(10.0cm, 0.6cm, 3.4cm, 0.65cm, [match offerto])
  #node(14.2cm, 0.6cm, 2.2cm, 0.65cm, [`done`], fill: paper)
  #node(8.0cm, 2.2cm, 3.4cm, 0.65cm, [`accept` / `decline`])
  #arrow((2.9cm, 0.6cm), (4.3cm, 0.6cm))
  #arrow((6.9cm, 0.6cm), (8.3cm, 0.6cm), label: [trovato])
  #arrow((11.7cm, 0.6cm), (13.1cm, 0.6cm), label: [`q`, altro])
  #arrow((10.0cm, 0.93cm), (9.2cm, 1.87cm), label: [`y`, `n`, `^`], label-dx: 22pt, label-dy: 0pt)
  #arrow((6.8cm, 2.2cm), (5.6cm, 0.93cm), label: [`seek`], label-dx: -30pt, label-dy: 0pt)
  #arrow((5.6cm, 0.27cm), (14.2cm, 0.27cm), dash: "dashed")
  #note(7.2cm, -0.25cm)[non trovato]
]

Il testo da inserire lo calcola, per ogni corrispondenza,
`expand_replacement`, che riceve il modello di sostituzione, la corrispondenza,
il testo effettivamente trovato e `preserve_case`:

- `\1`…`\9` sono i gruppi catturati; un gruppo che non ha partecipato, o
  qualsiasi gruppo con un modello letterale (che non ne ha), diventa la
  stringa vuota;
- `\0` e `\&` sono l'intera corrispondenza, presa dal testo (`matched`) e non dal
  gruppo 0, così funzionano anche con i letterali;
- `\\` è una barra rovesciata; una barra seguita da qualunque altra cosa resta
  com'è, così un percorso Windows si può scrivere senza raddoppiare le barre.

Con `preserve_case` (il valore di `case-replace` quando la ricerca ignora le
maiuscole) il risultato viene poi riscritto secondo `Casing::of(matched)`:

#ref-table(
  columns: (3.2cm, 1fr, 3.6cm),
  header: ([Corrispondenza], [`Casing`], [`foo` diventa]),
  [`BAR`], [`Upper`: tutte le lettere maiuscole (almeno due)], [`FOO`],
  [`Bar`, `B`], [`Capitalised`: la prima maiuscola, le altre minuscole], [`Foo`],
  [`bar`, `bAr`, `fooBar`, `42`], [`AsWritten`: minuscole, miste o nessuna lettera], [`foo`],
)

Sul lato dell'editor, `replace_this` cancella la corrispondenza e inserisce
l'espansione con le due porte (`delete_range`, `insert_text`), chiama `accept`
e poi cerca la successiva. Con `alone`, quando risponde a una domanda
(`replace-this`), chiude un gruppo di undo: `replace-back`, che è un undo,
toglie esattamente quella sostituzione. `replace_rest` (il `!` di
`query-replace`, e tutto `replace-string`) ripete `replace_this` senza
chiudere gruppi, così un undo toglie l'intera serie, e conta le sostituzioni
fatte. Il tetto di `len + 1` giri è controllato prima di ogni sostituzione;
nessuna sostituzione lo raggiunge davvero, perché ognuna fa avanzare la
scansione di almeno un carattere del testo originale.

== Il kill ring <kill-ring>

#estratto("text/kill_ring.rs")[
```rust
pub struct KillRing {
    entries: VecDeque<String>,  // la più recente in testa
    max: usize,                 // DEFAULT_KILL_RING_MAX = 60
    index: usize,               // da dove legge yank; azzerato da ogni kill
}
pub fn append(&mut self, text: String, direction: Direction) {
    if text.is_empty() { return; }
    match self.entries.front_mut() {
        Some(front) => {
            match direction {
                Direction::Forward => front.push_str(&text),
                Direction::Backward => front.insert_str(0, &text),
            }
            self.index = 0;
        }
        None => self.push(text),
    }
}
```
]

Un anello invece di un appunto singolo: uccidere del testo non distrugge quello
che si stava per incollare. Le operazioni:

- `push(text)` aggiunge una voce in testa e azzera `index`; il testo vuoto
  è ignorato, così una kill di niente non allontana ciò che si voleva incollare;
  poi `trim` scarta le voci oltre `max`.
- `append(text, direction)` unisce il testo alla voce più recente: in coda
  per una kill in avanti, in testa per una all'indietro. Una serie di `C-k`
  diventa così un'unica voce che si legge nell'ordine giusto, e una serie di
  `M-DEL` non viene assemblata al contrario.
- `current()` è ciò che inserisce `yank`; `rotate()` avanza `index` di uno (con
  giro) ed è ciò che usa `yank-pop`; `nth(n)` legge senza muovere l'anello.
- `set_max` (`set-kill-ring-max`) riduce subito l'anello; se `index` finisce
  oltre la fine torna a 0.

La decisione tra `push` e `append` non è dell'anello ma del compartimento
`KillYank` (`managers/kill_yank.rs`), che tiene due coppie di flag:
`killed_last`/`killed_this` e `yanked_last`/`yanked_this`. Una kill accoda se
anche il comando precedente era una kill; `roll_over`, chiamato all'inizio di
ogni comando, sposta «questo» in «precedente» e azzera «questo». Allo stesso
modo `yank-pop` è permesso solo se il comando precedente era uno yank, e
`last_yank` dice quale tratto di testo sostituire.

#canvas(height: 2.3cm)[
  #node(1.8cm, 0.6cm, 2.4cm, 0.6cm, [`C-k` (kill)])
  #node(5.4cm, 0.6cm, 2.4cm, 0.6cm, [`C-k` (kill)])
  #node(9.0cm, 0.6cm, 2.4cm, 0.6cm, [`C-f`])
  #node(12.6cm, 0.6cm, 2.4cm, 0.6cm, [`C-k` (kill)])
  #note(0.9cm, 1.15cm)[`push`]
  #note(4.3cm, 1.15cm)[`append` (prec. = kill)]
  #note(8.2cm, 1.15cm)[`killed_this` resta falso]
  #note(11.7cm, 1.15cm)[`push`: nuova voce]
  #arrow((3.0cm, 0.6cm), (4.2cm, 0.6cm))
  #arrow((6.6cm, 0.6cm), (7.8cm, 0.6cm))
  #arrow((10.2cm, 0.6cm), (11.4cm, 0.6cm))
  #note(0.2cm, 1.75cm)[tra un comando e l'altro `roll_over`: `killed_last = killed_this; killed_this = false`]
]

Se la variabile `clipboard-sync` è vera (la imposta `clipboard.lisp`), ogni
kill lascia anche la voce corrente in `pending_clipboard`. La `snapshot`
successiva la prende (`take_pending_clipboard`) e il TUI la manda al terminale
con una sequenza OSC 52. Prenderla invece di leggerla evita di rimandarla a
ogni ridisegno.

L'ultimo rettangolo ucciso o copiato non va nell'anello: sta in un campo a
parte di `KillYank`, una riga per stringa, e `yank-rectangle` lo legge da lì.

== I rettangoli <rettangoli>

Il punto e il mark sono due angoli; il rettangolo è il blocco di colonne che le
righe tra loro hanno in comune. Non è la regione, che dalla metà di una riga
alla metà di un'altra prende anche le righe intere in mezzo.

#estratto("text/rectangle.rs")[
```rust
pub struct Rectangle { pub top: usize, pub bottom: usize, pub left: usize, pub right: usize }
pub fn between(a: (usize, usize), b: (usize, usize)) -> Self {   // (riga, colonna)
    Self { top: a.0.min(b.0), bottom: a.0.max(b.0), left: a.1.min(b.1), right: a.1.max(b.1) }
}
```
]

`bottom` è incluso e `right` no: le righe sono un insieme di #emph[cose], le
colonne un intervallo di #emph[posizioni]. Un rettangolo largo zero è ammesso
ed è utile: è una posizione su ogni riga, che è ciò che serve a
`string-rectangle` per anteporre un prefisso a un gruppo di righe. Gli angoli
possono essere dati in qualsiasi ordine.

Le colonne sono caratteri, e un tab è una colonna, come in tutto l'editor.
Sullo schermo un tab arriva fino al prossimo multiplo di `tab-width`
(@righe), quindi su una riga con un tab il blocco disegnato non è quello che
il rettangolo prende: Emacs conta le colonne dello schermo, e qui la scelta
resta quella del modello.

`spans(text, rect)` traduce il rettangolo in un `Span` per riga, dall'alto:

#estratto("text/rectangle.rs")[
```rust
(rect.top..=rect.bottom.min(last_line)).map(|line| {
    let line_start = text.cursor_2d_to_1d(line, 0);
    let start = text.cursor_2d_to_1d(line, rect.left);    // limitato alla fine della riga
    let end = text.cursor_2d_to_1d(line, rect.right);
    let reached = start - line_start;
    Span { line, start, end, padding: rect.left - reached.min(rect.left) }
})
```
]

Tutto si regge sul fatto che `cursor_2d_to_1d` limita una colonna oltre la
fine della riga alla fine della riga. Su una riga corta entrambi gli estremi
cadono sulla fine e lo span è vuoto; `padding` dice quanti spazi mancano per
raggiungere il bordo sinistro. Esempio con `left = 4`, `right = 7`:

#ref-table(
  columns: (3.2cm, 2.4cm, 2.4cm, 1fr),
  header: ([Riga], [Span], [`padding`], [Testo coperto]),
  [`0123456789`], [4..7], [0], [`456`],
  [`01234`], [4..5], [0], [`4` (la riga finisce prima del bordo destro)],
  [`01`], [2..2], [2], [vuoto],
  [(riga vuota)], [0..0], [4], [vuoto],
)

Che cosa fare delle righe corte lo decide l'operazione. Togliere testo
(`kill-rectangle`, `copy-rectangle-as-kill`, `clear-rectangle`) prende ciò che
c'è e non allunga la riga. Mettere testo (`open-rectangle`, `yank-rectangle`,
`string-rectangle`) prima aggiunge il padding, perché una colonna che non
esiste è proprio ciò che quelle operazioni devono riempire. Gli span sono
dall'alto perché è l'ordine di lettura; chi modifica li percorre dal basso,
perché una modifica a una riga sposta tutti gli offset successivi.
`text_of` restituisce il testo di ogni span, con una stringa vuota per le righe
che non raggiungono il rettangolo, così il blocco mantiene la sua forma.

== Le liste di risultati <risultati>

Occur, grep e la lettura dell'output di un compilatore producono la stessa
cosa: una lista di posti dove andare. `results.rs` la definisce una volta, così
produrre la lista e percorrerla sono lavori separati. Così anche le primitive:
`primitives/occur.rs` produce le liste di occur e di grep (@ricerche), e
`primitives/results.rs` le legge, le percorre con `next-error`, ne attacca una
da Lisp e la mostra, e con `set-results-buffer` sceglie quella che `M-g n`
percorre, o nessuna.

#ref-table(
  columns: (2.6cm, 1fr),
  header: ([Campo di `Entry`], [Significato]),
  [`kind`], [`"buffer"` o `"file"`: altrimenti `*scratch*` e un percorso si distinguerebbero solo indovinando.],
  [`source`], [Nome del buffer o percorso del file.],
  [`line`, `column`], [Riga da 1, colonna da 0.],
  [`offset`], [Offset in caratteri, per `goto-char`.],
  [`text`, `start`, `end`], [La riga intera e la posizione della corrispondenza al suo interno.],
  [`at`], [La riga dell'elenco su cui la voce è mostrata, da 1, quando il produttore la dice. La lista di una ricerca ha un'intestazione e poi una voce per riga, e non serve; l'uscita di un compilatore nomina i posti sulle righe dove il compilatore li ha scritti, e serve.],
)

`Entry::new(kind, source, found)` copia i campi da un `Found` di `scan`;
`rendered()` produce la forma `file:riga: testo` di ogni strumento alla grep.
`Results` aggiunge il modello cercato, su che cosa (`over`), le voci,
`truncated`, `done` (falso mentre una scansione di sfondo è in corso), il
nome del buffer dove è stato messo l'ultimo evidenziatore (`marked`, per
toglierlo: per una voce in un file, il buffer in cui la visita è finita, non il
percorso che la voce dà) e la voce corrente.

#estratto("text/results.rs")[
```rust
pub fn step(&self, step: isize) -> Option<usize> {
    if self.entries.is_empty() { return None; }
    let next = match self.current {
        None if step >= 0 => 0,                    // prima visita in avanti: la prima
        None => self.entries.len() - 1,            // prima visita indietro: l'ultima
        Some(current) => {
            let next = current as isize + step;
            if next < 0 || next as usize >= self.entries.len() { return None; }
            next as usize
        }
    };
    Some(next)
}
```
]

Il passo non fa il giro, di proposito: la fine della lista è un'informazione
(«era l'ultimo»), e ricominciare in silenzio farebbe correggere due volte il
primo errore. Un insieme di risultati vive nel buffer che lo mostra, in
`Buffer::data` sotto la chiave `"results"` (`RESULTS_KEY`): quando il buffer
viene chiuso i risultati spariscono con lui, e rinominarlo non rompe nulla.
Le voci conservano riga, colonna e offset, e alla prima visita di un posto
ricevono un #emph[marcatore] nel buffer che lo mostra, loro e tutte quelle
della stessa sorgente, come fa Emacs con gli errori di una compilazione: una
voce della tabella `Markers` del buffer (`buffer/markers.rs`), un offset che
le tre porte spostano come gli overlay, e che un inserimento proprio lì spinge
avanti, così resta sulla corrispondenza. Da lì le visite vanno al marcatore,
e righe aggiunte o tolte sopra non le spostano. I marcatori stanno in
`Results::markers`, per voce; una lista rifatta, come quella di una
compilazione prima di ogni passo, li passa alle voci che sono lo stesso posto
(`Entry::place`) e toglie gli altri, e una lista chiusa li toglie tutti dai
buffer in cui erano.

Dove una lista si mostra lo decide `editor/results.rs`. Accanto a ogni lista,
nei dati del suo buffer, sta una `Presentation`: chi l'ha prodotta, da quale
finestra e da quale buffer è stata chiesta, quale buffer ha preso il posto e
in quale finestra si vede. `prepare_results_buffer` sceglie il buffer di
un'esecuzione nuova: con `results-reuse-buffer`, la lista più recente dello
stesso produttore e dello stesso modo, fermando il lavoro che vi scriveva,
purché si chiami come la radice del nome chiesto (`named_after`: la radice o
la radice con `<N>`); altrimenti un buffer nuovo. Così `*app-compile*` e
`*lib-compile*`, entrambe di `compile` in `compilation-mode`, non si rubano
il buffer: `shell-command-start` prende il nome come quarto argomento, e
`compile` lo passa e lo tiene per `g`. `display_results` la mostra nella finestra con il
focus, se `results-display-location` è `same-window`, o in una striscia in
basso, riusando quella che mostra una lista nello stesso modo: occur e grep,
due produttori le cui liste sono in `occur-mode`, si passano la striscia,
mentre una compilazione ha la sua. `select_results_target` sceglie la finestra in cui una
visita apre il posto (la lista stessa con `results-visit-same-window`), e
`quit_results` chiude la striscia o rimette il buffer che la lista aveva
sostituito.

Il percorso di una voce in un file si legge nella directory della lista,
`directory_of` del suo buffer (@directory-di-lavoro), e passa a `find-file` già
assoluto. Una lista che ha una directory sua, come l'uscita di `compile`, legge
dunque i nomi relativi dove la build è girata, anche dopo un `cd` e anche con
`M-g n` chiesto da un altro buffer; una lista senza, come quella di `grep`, i
cui percorsi sono già assoluti, li legge nella directory di lavoro.

Come una lista #emph[nomina] i file che mostra è un'altra cosa, e la decide
`results-path-style`: `relative`, il default, dalla directory di lavoro in cui
la lista è stata chiesta, o `absolute`. `EditorState::listing_base` dà quella
directory, la `default_directory` del momento, o nessuna per `absolute`, e la
si prende quando l'esecuzione parte: il thread di `grep` la porta con sé in
`TreeSearch::names_from`, la lista dei findings la tiene fra i dati del suo
buffer per i ridisegni, `lsp--find` la passa alla risposta che arriverà dopo.
`paths::listed_name` scrive il nome con `paths::relative_path`, che sale con
`..` fin dove i due percorsi si incontrano e rinuncia quando hanno in comune
solo la radice, o niente, come due dischi di Windows: lì il nome resta
assoluto. La voce conserva comunque il percorso intero, sicché il nome scritto
è solo testo, e una visita non dipende né dallo stile né da un `cd` venuto
dopo. Dal Lisp lo stesso nome lo dà `results-file-name`.

== Il riempimento <riempimento>

Riempire vuol dire disporre di nuovo le parole di un paragrafo, quante ne
stanno su ogni riga prima di una colonna, dietro un prefisso. Le parti sono
due, come per la ricerca: `text/fill.rs` sa di prefissi e di colonne e nulla
di buffer e di modi; `primitives/fill.rs` trova nel buffer il paragrafo, o il
commento, e i suoi prefissi, e fa la modifica.

#ref-table(
  columns: (3.6cm, 1fr),
  header: ([In `text/fill.rs`], [Che cosa fa]),
  [`Measure`], [La colonna da non superare, la larghezza di un Tab e quante celle prende un carattere: una funzione ricevuta, `ui::width::char_cells` dall'editor, perché `text/` non usa `ui/`. `column_after` dice dove finisce un testo che comincia a una colonna.],
  [`lay_out`], [Le parole in righe, la prima dietro un prefisso e le altre dietro un secondo, finché `colonna + 1 + parola` non supera la larghezza; una parola troppo lunga ha una riga sua.],
  [`comment_prefix`], [Il prefisso di commento di una riga: rientro, l'apertura più lunga tra quelle del modo, altri caratteri uguali all'ultimo dell'apertura o un `!` (`///`, `//!`, `;;;`), e gli spazi dopo.],
  [`break_at`], [Dove spezzare una riga che si sta scrivendo: l'ultima serie di spazi la cui parola precedente finisce entro la colonna, o la prima dopo una prima parola troppo lunga; nulla se il testo, senza gli spazi finali, sta nella colonna.],
)

In `primitives/fill.rs` ogni riga ha un `Kind`: vuota (anche un commento
senza testo dopo l'apertura), codice, testo dietro il suo rientro, commento
dietro il suo prefisso. In un modo con commenti di riga ogni riga che non è
un commento è codice; in uno senza, è testo. `paragraph_at` allarga la riga
del punto in su e in giù finché le righe sono dello stesso gruppo
(`Kind::joins`): testo con lo stesso rientro, o commenti con lo stesso
prefisso a meno degli spazi dopo l'apertura. `filled` prende le parole dopo il
prefisso di ogni riga e le dispone dietro il prefisso della prima riga e
quello della seconda. `refill` sostituisce il testo solo se cambia, con
`delete_range` e `insert_text` nello stesso gruppo di undo, e rimette il
punto dopo lo stesso numero di caratteri di parola, prefissi esclusi
(`words_before`, `after_words`). `fill-region` raccoglie i paragrafi che
toccano le righe della regione e li riempie dall'ultimo, così le righe di
ognuno sono ancora dove sono state trovate, spostando il punto della
differenza di lunghezza di quelli prima di lui.

La colonna la legge `setup`, un lock alla volta: il modo e il valore del
buffer (la chiave `fill-column` dei dati del buffer, quella che `buffer-get`
legge e `set-fill-column` scrive), poi la proprietà `fill-column` del modo e
la variabile, poi le aperture dei commenti di riga dalla tabella sintattica.
`current-fill-column` dà al Lisp quella colonna, così che un modulo non
ripeta la regola. `string-fill` è `lay_out` su una stringa, senza prefissi e
con la misura dello schermo: le parole di una cella di tabella vanno a capo
come quelle di un paragrafo.
`do-auto-fill` usa `break_at` sulla parte della riga prima del punto, e mette
al posto degli spazi un a capo e il prefisso di continuazione. Ripete finché
la coda sta nella colonna. `auto-fill-mode`, nel modulo `fill` (@mod-fill), lo
chiama dopo uno spazio o un Tab scritto; dopo `newline` lo chiama con `t`,
per riempire la riga appena terminata mantenendo il punto dopo l'a capo.

`fill-separate-list-items` riconosce punti elenco e numeri seguiti da `.` o
`)`: `Kind::List` porta il prefisso iniziale e quello sospeso. Un elemento
comincia sempre un paragrafo; le continuazioni con il suo rientro ne fanno
parte anche quando il punto è su una di esse. `fill-separate-comments`
sceglie invece se ogni riga di commento è un paragrafo a sé; `fill-comments`
può escludere i commenti da ogni riempimento. Le tre opzioni sono distinte.

La guida verticale è composta in `ui/fill_column.rs` nelle righe già pronte
per entrambi gli host. `snapshot` legge prima dei lock della composizione
le colonne dei buffer che hanno `auto-fill-mode` o `auto-fill-column`
acceso, con la stessa `column_for` del riempimento. Le impostazioni
`auto-fill-column-show-guide` e `auto-fill-column-character` controllano
visibilità e carattere; il carattere deve occupare una cella. La guida
sostituisce solo celle vuote, con la faccia `fill-column-indicator`, non
tocca il buffer o la mappa delle posizioni e segue lo scroll orizzontale.

Le decisioni:

+ *Un paragrafo ha un solo rientro.* In Emacs un paragrafo finisce solo a una
  riga vuota, e `M-q` sotto un titolo attaccato al testo, come nelle pagine
  di questo manuale dell'utente, unisce il titolo al paragrafo. Qui una riga
  con un altro rientro comincia un altro paragrafo. Il prezzo è che un rientro
  sospeso nel testo (una prima riga meno rientrata delle altre) non si
  riempie come un paragrafo solo, salvo gli elenchi riconosciuti; nei commenti
  sì, perché il gruppo ignora gli spazi dopo l'apertura.
+ *Nel codice solo i commenti.* Riempire righe di codice le romperebbe, e il
  modo non ha regole per spezzare un'espressione: `M-q` su codice lo dice e
  non fa nulla, e `do-auto-fill` non spezza. Così `auto-fill-mode` si può
  accendere anche in un modo di programmazione.
+ *Solo i commenti di riga.* Le righe interne di un `/* */` non hanno un
  prefisso dichiarato dal modo (` * ` è una convenzione, non una sintassi): si
  trattano come codice, e il manpage `filling` lo dice nei limiti.
+ *La colonna del buffer nei suoi dati.* `set-fill-column` vale per un buffer,
  come in Emacs, dove `fill-column` è locale al buffer; qui non ci sono
  variabili locali, e i dati del buffer, sotto una chiave che anche Lisp legge,
  ne fanno le veci.
+ *Uno spazio solo tra le parole.* Due spazi dopo un punto diventano uno:
  riconoscere la fine di una frase chiederebbe regole per lingua.

== Le decisioni <decisioni-testo>

+ *`text/` è una directory, con una regola d'ammissione.* Un file sta qui se
  lo potrebbe usare un programma che non è un editor. Messi alla radice del
  crate, accanto a `editor/` e `ui/`, questi file farebbero una lista di
  moduli senza un principio, e lo strato sarebbe soltanto descritto. Una
  directory lo rende visibile e controllabile: `layering_tests` fallisce se un
  file di qui nomina l'editor o l'interprete.
+ *Ricerca e sessioni stanno sotto l'editor.* La ricerca ha bisogno solo di un
  testo che dia i caratteri per posizione: né punto, né mark, né undo, né
  lock. Così si prova su un buffer qualunque, senza un editor intorno, e la
  ricerca incrementale, la sostituzione e occur non possono avere due idee
  diverse di che cosa sia una corrispondenza. Lo stesso vale per l'aritmetica
  di una sostituzione: da dove riparte, di quanto sposta ciò che segue,
  quando si ferma.
+ *Un'espressione cerca su una copia del testo.* Il motore (`regex`) lavora su
  una `&str`, quindi la ricerca con un'espressione copia il buffer a ogni
  chiamata, mentre quella letterale non copia nulla. La ricerca incrementale
  ricerca a ogni tasto, e su un buffer grande una ricerca con un'espressione
  costa una copia per tasto. È la versione semplice; quella che scala darebbe
  il testo a pezzi, senza copiarlo, alla ricerca a flusso di
  `regex_automata`.
+ *Le espressioni di `string-match` si compilano una volta.* Compilarne una
  costa circa sette decimi di millisecondo: niente quando un modo dichiara la
  sua grammatica, un blocco quando succede in un ciclo. I moduli chiamano
  `string-match` per ogni elemento: la sorgente dei completamenti del manuale
  toglie l'estensione a ogni pagina che trova, e senza la cache quattromila
  pagine sarebbero quattromila compilazioni, 2,7 secondi a ogni Tab sul thread
  che disegna. Con la cache le stesse chiamate costano venti millisecondi.
+ *La cache è per thread, e quando è piena si svuota tutta.* Per thread,
  perché trovare una corrispondenza non prenda un lock: Lisp gira sul thread
  dei comandi e su quello dell'esecutore, e una tabella condivisa li
  metterebbe l'uno sulla strada dell'altro nella chiamata più frequente che
  c'è. Svuotarla tutta invece di scartare le voci vecchie basta: le
  espressioni vengono dal sorgente dei moduli e sono qualche decina, e il
  limite serve solo a un programma che le #emph[genera] dal suo input. Buttare
  tutto costa una compilazione per ognuna ancora in uso, cioè, nel caso
  peggiore, il comportamento senza la cache.
+ *Ricerca incrementale e sostituzione sono sessioni, non cicli.* Una ricerca
  incrementale è un ciclo sui tasti, e una sostituzione un ciclo sulle
  risposte; ma in rsedit non c'è una lettura bloccante di un tasto, perché i
  tasti arrivano uno per giro del ciclo degli eventi, e un pulsante di
  un'interfaccia grafica non è una lettura affatto. Il ciclo è quindi rovesciato,
  come la raccolta degli argomenti con `PendingCommand` (@comandi): la sessione
  tiene ciò che il ciclo terrebbe nelle sue variabili, e chi la guida chiama un
  metodo per ogni giro. La sessione non nomina buffer, finestre o lock, solo il
  nome del buffer e posizioni nel suo testo: si legge e si scrive senza tenere
  nulla, e descrive una ricerca in un buffer che non è il corrente, come è
  sempre mentre il prompt è aperto.
+ *La sostituzione segue le maiuscole di ciò che sostituisce.* Una ricerca che
  ignora le maiuscole e una sostituzione letterale trovano il posto giusto e
  ci scrivono la cosa sbagliata: sostituire `colour` con `color` in un
  documento trasforma il `Colour` a inizio frase in `color`, e ognuno va
  corretto a mano. È ciò che più si nota quando manca.
+ *Un anello solo per tutto l'editor.* Uccidere in un buffer e incollare in un
  altro è lo scopo del kill ring: l'anello sta sull'editor, in `KillYank`, e
  non sul buffer, così il testo passa da uno all'altro.
+ *Una colonna dentro un carattere è la posizione prima di esso.* Una
  colonna UTF-16 che cade tra le due metà di una coppia surrogata, o una
  colonna UTF-8 tra i byte di un carattere, non indica un carattere: chi la
  manda ha contato male, o in un'altra unità. `position` la porta all'inizio
  del carattere, così il risultato è sempre una posizione vera e la
  conversione all'indietro dà una colonna che si può rimandare. L'alternativa,
  un errore, lascerebbe al chiamante una correzione che farebbe comunque in
  uno dei due modi.
+ *Una riga finisce solo a un a capo.* Un ritorno a capo prima dell'a capo è
  un carattere della riga e si conta nella colonna, come lo conta
  `BufferTrait`. Chi conta le righe anche ai ritorni a capo soli vede un'altra
  divisione in righe, che la conversione non prova a imitare: il testo che
  l'editor tiene ha una sola idea di riga.
+ *Una riga corta resta nel rettangolo.* Una riga che finisce prima del bordo
  sinistro è comunque una delle righe del rettangolo, con uno span vuoto e il
  suo `padding`. Toglierla farebbe dipendere l'altezza del blocco da ciò che
  contiene.
+ *Il punto e l'evidenziazione della sostituzione stanno nell'editor, la
  domanda no.* Spostare il punto sulla corrispondenza serve a ogni vista, e una
  vista che dovesse farlo da sé potrebbe sbagliarlo; segnare la corrispondenza
  pure, perché una corrispondenza che non si vede è inutile in ogni vista. Ciò
  che resta alla vista è chiedere: nulla in `editor/replace.rs` mette una
  domanda sullo schermo o legge un tasto. Una vista che disegna da sé toglie
  l'overlay `replace-match`.

// ===========================================================================
= Modi <modi>
// ===========================================================================

== Il modo maggiore

Un buffer ha un solo modo maggiore, nominato in `current_mode`. Il modo è un
`MajorMode` (`modes/mod.rs`) nel registro di `Modes`:

#ref-table(
  columns: (4.6cm, 1fr),
  header: ([Campo], [Contenuto]),
  [`keymaps`], [Le associazioni del modo, consultate prima di quelle globali.],
  [`grammar`], [Regole e regioni di colorazione (`add-syntax-rule`, `add-syntax-region`).],
  [`hooks`], [Hook per nome (`post-command-hook`, `post-self-insert-hook`, `after-close-hook`, …), aggiunti con `(add-hook MODO NOME FUNZIONE)`.],
  [`completion_functions`], [Le fonti di `completion-at-point` per questo modo.],
  [`syntax_table`], [Delimitatori, stringhe, commenti, quote dei caratteri: ciò che legge lo scanner delle espressioni; `None` per la tabella predefinita.],
  [`lighter`], [Per un modo minore, ciò che la riga di stato mostra mentre è acceso; `None` per un modo maggiore (@modi-minori).],
)

`Modes` contiene inoltre la keymap globale, le fonti di completamento globali,
la keymap transitoria, i tasti di ripetizione e le regole dei modi minori. Gli
hook globali valgono per ogni modo e si concatenano a quelli del modo. La lista
`auto_modes` associa ogni espressione regolare di `add-auto-mode` al modo e alla
feature facoltativa. La scelta è copiata fuori dal registro prima che il
caricatore possa eseguire Lisp.

`make-mode` registra un `MajorMode` nuovo sotto il nome dato. Se il nome
esiste già (`EditorState::make_mode`), il modo resta con i suoi tasti, i suoi
hook e i suoi completamenti, chiunque li abbia dati, e ricominciano da capo
soltanto la grammatica e la tabella sintattica: il file di un modo le
costruisce aggiungendo, e ricaricato dopo una modifica le avrebbe doppie, mentre
`define-key` sostituisce un legame e `add-hook` non ripete una funzione. Come
`set_mode`, sposta l'edizione delle grammatiche, così ciò che era colorato con
la vecchia si colora di nuovo.

Le proprietà dei simboli completano il modo senza toccare la struttura Rust;
le primitive Rust dell'indentazione e `indent.lisp` leggono queste:

```lisp
(put 'rust-mode 'tab-width 4)
(put 'risp-mode 'indent-function 'lisp-indent-line)
(put 'python-mode 'indent-levels-function 'python-indent-levels)
(put 'rust-mode 'indent-region-style 'shift)
```

== I modi minori <modi-minori>

Un modo minore è un `MajorMode` con un'etichetta (`lighter: Some(...)`, anche
vuota): sta nello stesso registro dei modi maggiori, così `define-key` e
`add-hook` gli danno tasti e hook con le primitive di sempre, ma un buffer non
lo può avere come modo maggiore (`set-major-mode` lo rifiuta). Lo si accende e
spegne in un buffer alla volta: `Buffer::minor_modes` è la lista di quelli
accesi, nell'ordine in cui lo sono stati, ognuno con il nome e l'etichetta
copiata all'accensione (`ActiveMinor`).

#ref-table(
  columns: (3.8cm, 1fr),
  header: ([Dove conta], [Come]),
  [I tasti], [`keymap_modes` mette dopo la keymap locale quelle dei modi minori accesi, dall'ultimo acceso, e poi quella del modo maggiore; `source_of` dà a un legame trovato in un modo minore la sorgente `Minor`, che `key-binding` e `C-h b` chiamano `"minor"`.],
  [Gli hook], [`before-save-hook` usa il percorso che interrompe il salvataggio al primo errore (@file-su-disco); gli altri passano da `run_hook`, che prende i modi minori del buffer corrente e chiama `run_hook_of`: prima gli hook del modo maggiore, poi quelli di ogni modo minore acceso, nell'ordine di accensione, poi i globali (`Modes::hooks_for`). `after-close-hook` riceve i modi minori del buffer chiuso, presi prima che se ne vada.],
  [L'accensione], [`minor_mode_on` e `minor_mode_off` cambiano la lista sotto il lock del buffer e poi, rilasciato, fanno girare `minor-mode-hook` del modo, e quelli globali con quel nome, con il buffer corrente (`run_minor_mode_hook`).],
  [Le regole], [`minor-mode-enable` registra in `Modes::minor_rules` una coppia (modo maggiore, o nessuno per tutti; modo minore). `apply_minor_rules` accende quelli che valgono per il modo del buffer, dopo `major-mode-hook` e prima di `after-change-major-mode-hook`, in `initialize_buffer` e in `change_major_mode`. `minor-mode-disable` toglie la coppia registrata con gli stessi due argomenti (`Modes::remove_minor_rule`), e lascia i buffer come sono.],
  [Il Rust], [Dove l'effetto di un modo è in Rust, il codice chiede a `Buffer::minor_mode_enabled` un nome che conosce, sotto il lock del buffer che ha già: `visual_lines::MODE` (@righe-visive), `SHOW_PAREN_MODE`, `WHITESPACE_MODE` e `hl-line-mode` (@evidenziazioni), `subword-mode` (@movimento), `gutter::MODE` (@margine), `OVERWRITE_MODE` (@primitive-modifica), `AUTO_REVERT_MODE` (@mod-auto-revert). Il modo lo fa un modulo Lisp; il solo che fa il nucleo è `READ_ONLY_MODE` (@decisioni-buffer).],
  [Il cambio di modo maggiore], [`change_major_mode` svuota la lista sotto lo stesso lock con cui cambia il modo, senza far girare hook, lasciandovi solo `read-only-mode`, e poi applica le regole del modo nuovo.],
  [La riga di stato], [`%n` scrive le etichette non vuote, ognuna dopo uno spazio, dalla lista del buffer: `expand_mode_line` non deve chiedere il registro.],
)

In Lisp, `define-minor-mode` (modulo `commands`, @mod-commands) fa un modo
minore e un comando con lo stesso nome e la specifica `"P"`, che legge il
prefisso con `minor-mode-wanted-p` come in Emacs: niente per invertire, un
numero positivo o `C-u` per accendere, zero, un negativo o `-` per spegnere.

`define-globalized-minor-mode`, nello stesso modulo, fa di un modo minore un
comando che lo accende in ogni buffer o lo spegne in tutti. L'espansione ha
una variabile con il nome del comando, che dice se è acceso; una funzione
privata, `NOME--apply`, che passa tutti i buffer (`all-buffer-names`,
`with-current-buffer`), accendendo o spegnendo come dice la variabile; e il
comando, che cambia la variabile e chiama `NOME--apply`. Dove accendere lo
decide TURN-ON, una funzione chiamata con il buffer corrente, e allora una
seconda funzione privata, `NOME--enter-buffer`, aggiunta a
`after-change-major-mode-hook` di ogni modo, la chiama nei buffer nuovi. Senza
TURN-ON il modo vale in ogni buffer, e `NOME--apply` lo chiede per tutti i
modi maggiori con `minor-mode-enable`, o lo toglie con `minor-mode-disable`.
ON, l'ultimo argomento, fa partire la variabile a `t` e accende il modo
quando lo si definisce, senza messaggio: così `show-paren`, `whitespace` e
`auto-revert` accendono il loro. Nulla di questo è in Rust: il registro non sa
che un modo è globale.

Le decisioni:

+ *Nello stesso registro.* Un modo minore ha keymap e hook come un modo
  maggiore, e le primitive che li danno chiedono un nome di modo: con un
  registro solo funzionano senza cambiare. Lo distingue l'etichetta, che solo
  un modo minore ha. Scartato: un registro a parte, che avrebbe raddoppiato
  `define-key`, `add-hook` e il loro aiuto.
+ *Dopo la keymap locale.* La keymap locale è quella di vim, che prende tutto
  il buffer per uno stato: come le mappe di emulazione di Emacs, sta sopra i
  modi minori. Tra due modi minori vince l'ultimo acceso, che è quello che chi
  scrive ha voluto più di recente.
+ *Spenti, senza hook, quando cambia il modo maggiore.* Come Emacs, che li
  perde con le variabili locali del buffer: un `auto-fill-mode` acceso per un
  file di testo non resta acceso se il buffer diventa Rust. Le regole del
  modo nuovo li riaccendono, con i loro hook. Far girare gli hook di
  spegnimento vorrebbe dire eseguire Lisp mentre il buffer sta cambiando
  modo, prima dei suoi `major-mode-hook`. Fa eccezione `read-only-mode`, che
  resta (@decisioni-buffer).
+ *L'etichetta copiata nel buffer.* La riga di stato si compone con il buffer
  e i lock del fotogramma: leggere il registro lì vorrebbe dire prendere
  `modes` sotto `windows` e `buffers`, che l'ordine dei lock non consente
  (@ordine-lock). Un'etichetta cambiata con `make-minor-mode` vale per i
  buffer dove il modo si accende da allora.
+ *Solo per buffer, e ovunque con una regola.* Non c'è un modo minore
  globale. Un modo che vale ovunque --- `show-paren-mode`, `whitespace-mode`,
  `electric-indent-mode` --- è un modo minore che il suo modulo chiede per
  ogni modo maggiore con `minor-mode-enable`, e accende nei buffer già aperti:
  da sé, o con il suo modo globale acceso da ON.
  Un buffer che lo spegne da solo lo ritrova acceso quando cambia modo
  maggiore, come ogni modo chiesto da una regola; `minor-mode-disable` toglie
  la regola, per i buffer che verranno. Scartato: una variabile globale con
  una proprietà per modo maggiore, un secondo meccanismo per la stessa
  domanda, che non sa rispondere per un buffer solo. Lo dice il manpage
  `modes` nei limiti.
+ *Il modo globale è un comando con una regola o uno hook, non uno stato del
  registro.*
  `define-globalized-minor-mode` non aggiunge un secondo genere di modo: il
  modo resta acceso buffer per buffer, e ciò che è globale è la variabile che
  dice se accenderlo nei buffer nuovi. Con TURN-ON lo accende lo hook
  `after-change-major-mode-hook` e non una regola di `minor-mode-enable`,
  perché una regola vale per un modo maggiore o per tutti, e non può
  chiedere a TURN-ON se un buffer visita un file; lo hook gira dopo le regole,
  e di nuovo a ogni cambio di modo maggiore, che i modi minori li toglie.
  Senza TURN-ON basta la regola, ed è meglio: si applica prima degli hook del
  modo maggiore, che lo possono ancora spegnere in un modo solo, mentre lo hook
  globale, che gira dopo quelli dei modi, lo riaccenderebbe; e
  `minor-mode-disable` la toglie come toglie ogni altra regola. Come in
  Emacs, spegnere il comando spegne il modo in tutti i buffer, anche dove
  era acceso a mano: ricordare chi lo aveva acceso vorrebbe dire uno stato
  per buffer che nessun altro legge.
+ *Il Rust legge il nome nel buffer, non l'ambiente.* La fotografia e il
  movimento hanno già il buffer sotto lock: chiedergli se un modo è acceso
  non prende altri lock e non chiama l'interprete. La pulizia al salvataggio
  usa invece l'hook del modo minore, eseguito senza lock (@file-su-disco). Senza il modulo che lo
  fa, il modo non c'è e non è acceso in nessun buffer: il nucleo da solo non
  disegna coppie né spazi, e non pulisce.

== Gli hook <hook>

Un hook è un nome, una stringa, sotto il quale i modi e la metà globale di
`Modes` tengono una lista di funzioni (`MajorMode::hooks`,
`Modes::global_hooks`). `run_hook` e `run_hook_of` (`editor/modes.rs`) ne
copiano fuori le funzioni con `Modes::hooks_for` --- quelle del modo
maggiore, poi quelle di ogni modo minore acceso, poi le globali --- e le
chiamano senza lock (@ordine-lock).

Accanto alle liste, `Modes::declared_hooks` registra che cosa ogni hook è:
una `HookDeclaration` con la documentazione, i nomi degli argomenti con cui
le funzioni sono chiamate, la portata e se l'hook è dell'editor. La tabella
`HOOKS` di `editor/hooks.rs` dichiara all'avvio, subito dopo le impostazioni,
gli hook che il Rust esegue; un modulo dichiara i suoi con `define-hook`
(`primitives/hooks.rs`). Le liste e le dichiarazioni sono indipendenti: si
può aggiungere una funzione a un hook che nessuno ha dichiarato, e una
dichiarazione non tocca le funzioni già aggiunte.

Che cosa ne vede chi scrive la configurazione --- quando gira ogni hook, in
quale buffer, che cosa riceve, come se ne dichiara e se ne esegue uno ---
lo dice la pagina `hooks` del manuale dell'utente, casa di `add-hook` e
delle primitive di questa sezione; la pagina `modes` ne tiene solo il
rimando. La pagina elenca ogni hook dichiarato, divisi per portata:
`every_hook_declared_is_on_the_page_of_the_hooks` la tiene al passo con
`HOOKS` e con i `define-hook` dei moduli, e
`the_examples_of_the_hooks_page_work_as_written` ne esegue gli esempi così
come sono scritti. `C-h v` su un hook rimanda alla stessa pagina, che nessun
SYNOPSIS può nominare perché un hook è una stringa e non un nome.

#ref-table(
  columns: (4.6cm, 1fr),
  header: ([Portata], [Funzioni eseguite]),
  [`Buffer`], [Quelle dei modi del buffer corrente, poi quelle per ogni modo: la regola di `hooks_for`.],
  [`Global`], [Solo quelle per ogni modo, aggiunte con `nil`: `kill-editor-hook`, gli hook delle schede e `window-size-change-functions`, che non riguardano un buffer.],
)

Un modulo esegue un hook con `run-hooks` e `run-hook-with-args`, o fino alla
prima funzione che risponde (`-until-success`) o che rifiuta
(`-until-failure`). Tutte passano da `EditorState::run_hook_with`, che legge
la portata dichiarata, sceglie i modi del buffer corrente o nessuno, e
chiama le funzioni con gli argomenti citati: sono valori, non forme da
valutare di nuovo. Il nucleo esegue i suoi con `run_hook_of`, sullo stesso
`call_hook_functions`. Una funzione che fallisce va nel log e si salta: non
risponde e non rifiuta.

`hook-info`, `all-hooks` e `hook-functions` leggono il registro; `C-h v`
descrive un hook come una variabile (`help.lisp`). `add-hook` consulta la
dichiarazione solo per avvisare nel log: di un hook che nessuno ha
dichiarato, quasi sempre un nome sbagliato, e di un modo dato a un hook
globale, che la funzione non la chiamerebbe mai.

+ *Un registro, non variabili.* In Emacs un hook è una variabile e la sua
  documentazione quella della variabile. Qui le liste stanno nei modi, sotto
  il loro lock, e una variabile per hook sarebbe una seconda copia da tenere
  allineata; il registro documenta senza duplicare. Gli argomenti dichiarati
  sono documentazione: chi esegue l'hook li passa, il registro non li
  controlla.
+ *I nomi dicono gli argomenti.* Come in Emacs, un nome in `-hook` è di un
  hook le cui funzioni non prendono argomenti, uno in `-functions` di uno che
  ne passa o che si ferma alla prima risposta. `define-hook` rifiuta un nome
  in `-hook` con argomenti e un nome che non finisce in nessuno dei due.
+ *Un hook dell'editor non si ridichiara.* Un modulo che dichiarasse
  `after-save-hook` ne cambierebbe la documentazione e la portata per tutti.
  Uno suo si ridichiara invece senza errore, perché un modulo ricaricato
  rifà le sue `define-hook`.
+ *L'avviso, non il rifiuto.* `add-hook` su un nome non dichiarato aggiunge la
  funzione lo stesso: un modulo può aggiungere a un hook di un altro prima che
  questo sia caricato e lo dichiari.
+ *Gli agganci dei moduli sono hook.* Dove un modulo chiede agli altri una
  risposta --- i buffer da offrire, la shell, l'esecuzione di `compile` e
  `M-!`, la radice di un server --- esegue un hook in `-functions` fino alla
  prima risposta (@agganci-tab). Prima erano variabili a una funzione, e chi
  si aggiungeva salvava la precedente e la chiamava: due moduli che non lo
  facevano, o caricati in un altro ordine, si pestavano i piedi. Le variabili
  del nucleo con gli asterischi, come `*minibuffer-read-function*`, restano a
  una funzione: sostituiscono un pezzo intero dell'interfaccia, e due non
  avrebbero senso.
+ *Le finestre si confrontano, non si osservano.* `window_changes.rs` tiene
  una fotografia delle finestre --- il buffer di ognuna, quella scelta, la
  forma della disposizione --- e la confronta con quelle di adesso alla fine
  di ogni comando, dopo `post-command-hook`, e in `tick`, per ciò che un
  timer o una callback hanno cambiato; da ciò che è diverso vengono
  `window-buffer-change-functions`, `window-selection-change-functions` e
  `window-configuration-change-hook`, come in Emacs, che le esegue prima del
  ridisegno. Segnalare ogni cambiamento dove avviene chiederebbe un aggancio
  in ogni primitiva delle finestre, e un comando che ne fa molti darebbe
  molte chiamate; la fotografia ne dà una per finestra. Un prompt che prende
  il focus non conta come finestra scelta. La prima fotografia si prende
  prima di `init.lisp`.
+ *Prima di chiudere, si chiede.* `close_buffer` esegue, con il buffer
  corrente e ancora intero, `close-buffer-query-functions` fino al primo
  `nil`, che lo lascia aperto, poi `before-close-hook`; `after-close-hook`
  resta per quando non c'è più. Una domanda non può aspettare la risposta
  lì: la funzione risponde `nil`, chiede, e alla risposta richiude il buffer
  annotando che ha chiesto, come fa `eshell` con una shell viva
  (`eshell--close-query`). `ClosingGuard` segna il buffer mentre i due hook
  girano: richiuso da lì, `close_buffer` risponde `false` invece di chiedere
  di nuovo. Le domande del nucleo sulle modifiche non salvate vengono prima,
  nella primitiva.
+ *I prompt hanno i loro due.* `minibuffer-read` esegue
  `minibuffer-setup-hook` dopo che il lettore ha aperto il prompt e gli ha
  dato testo iniziale, default e storia, con `run_buffer_hook`: le funzioni
  del modo del prompt, poi quelle per ogni modo. `minibuffer-exit-hook` lo
  esegue `minibuffer--exit`, che `minibuffer-mode` e `read-passwd-mode`
  tengono su `before-close-hook`: un prompt si chiude in molti modi
  (`minibuffer-confirm`, `minibuffer-cancel`, la chiusura del buffer), ma
  sempre da `close_buffer`. Anche il prompt della ricerca incrementale è di
  `minibuffer-read`, e `isearch-mode` tiene `minibuffer--exit` come gli
  altri; la ricerca ha inoltre `isearch-mode-hook` e
  `isearch-mode-end-hook`, nel buffer cercato.
+ *Ciò che una domanda crea non è un buffer aperto.* Un prompt e la sua
  lista di candidati nascono a ogni domanda: `initialize_buffer` non esegue
  per loro `buffer-created-hook` (il ruolo deriva da `Prompt` o
  `Completion`), come Emacs non ha un hook di creazione e non esegue gli
  hook dei suoi buffer interni. Gli hook del modo restano: `vim` mette il suo
  stato nel prompt da `after-change-major-mode-hook`, e `minibuffer-cleanup`
  e `minibuffer--exit` stanno sugli hook di chiusura di `minibuffer-mode`.
  Una funzione aggiunta per ogni modo li distingue con `buffer-role`.
+ *Directory, sessione e focus.* `cd` e `set-buffer-directory` eseguono
  `after-set-buffer-directory-hook` quando la directory del buffer è
  cambiata (`directory_set`); un `cd` dentro `with-directory` sposta quella
  della chiamata e non lo esegue. Il salvataggio periodico della sessione non
  scrive più dal suo lavoro: il passo deve al thread dei comandi
  `session--save` (`owe_last_call`), che esegue `before-session-save-hook` e
  poi passa la scrittura a un thread delle operazioni sui file
  (`save_session_in_background`); all'uscita lo esegue `save_session`. Il
  focus arriva dal front-end: dal terminale con `EnableFocusChange`, dalla
  finestra con `egui::Event::WindowFocused`, da un client come
  `Input::Focus`; `focus_changed` esegue `after-focus-change-functions` solo
  quando cambia.
+ *Il segnale di `track-changes`.* `track-changes-begin KEY SIGNAL` registra
  la funzione in `change_signals.rs` con la versione del buffer;
  `run_change_signals`, alla fine di ogni comando e in `tick`, chiama una
  volta, con il buffer e KEY, le funzioni dei buffer la cui versione è
  cambiata, e le dimentica finché `track-changes-begin` non le registra di
  nuovo; `track-changes-end` le toglie. Il modello resta a richiesta, come
  in `track-changes` di Emacs 30: il segnale dice soltanto che c'è qualcosa
  da chiedere. `lsp` lo usa sotto `lsp-signal`, così una rilettura del file
  o l'uscita di un processo arrivano al server senza aspettare un tasto.
+ *Gli stati si guardano, come le finestre.* `state_changes.rs` confronta
  alla fine di ogni comando e in `tick` lo stato di ogni buffer aperto (non
  i prompt) --- modificato, mark attivo --- e quello di ogni connessione, ed
  esegue `first-change-hook`, `activate-mark-hook`, `deactivate-mark-hook` e
  `remote-connection-functions` per ciò che è cambiato. Una modifica tiene il
  lock del buffer, dove il Lisp non può girare, e una connessione cambia su
  un thread suo: per questo dopo, e non mentre accade, diversamente da
  Emacs, dove `first-change-hook` gira prima della modifica. Gli altri hook
  minori si eseguono dove l'evento accade, sul thread dei comandi:
  `findings-changed-functions` in `finding-set` e `finding-clear`,
  `after-rename-tab-functions` in `tab-rename` (con argomenti al posto di
  variabili come `previous-tab`), `enable-theme-functions` in
  `select-theme`.
+ *Gli hook di comando tolgono chi fallisce.* `pre-command-hook` e
  `post-command-hook` girano a ogni tasto: una funzione che fallisce una
  volta fallirebbe a ogni tasto, riempiendo il log, anche durante il comando
  che serve a toglierla. `run_command_hook` la toglie dal modo per cui era
  stata aggiunta, come fa Emacs, lo dice nell'area dei messaggi e lascia
  l'errore intero nel log. Gli altri hook girano per eventi rari e la
  tengono: toglierla lì nasconderebbe un errore che si ripete di rado.

== I ruoli dei buffer <ruoli>

Un buffer ha, oltre al modo maggiore, un ruolo (`buffer/role.rs`,
`BufferRole`): `editing`, `prompt`, `completion`, `view`, `document-view`,
che deriva da `view`, e `terminal`. Il ruolo è indipendente dal modo maggiore: lo si dà con
`Buffer::with_role`, che prende il buffer per valore e quindi solo prima che
entri nella tabella, cioè prima di ogni suo hook (`new_buffer_as`), e resta
lo stesso per tutta la vita del buffer. Il campo è privato; `buffer-role` lo
legge.

Il ruolo decide quali modi minori il buffer ammette. Le regole stanno in
`Modes`, nel registro `MinorPolicies` (`managers/minor_policies.rs`): per
ogni coppia (ruolo, modo minore) una regola distribuita e una dell'utente,
ognuna `Permit` o `Revoke`.

#ref-table(
  columns: (3.8cm, 1fr),
  header: ([Dove conta], [Come]),
  [La risposta], [`MinorPolicies::decide` cerca la regola nel ruolo e poi in quelli da cui deriva (`BufferRole::lineage`): vince il ruolo più vicino che ne ha una, e in quel ruolo la regola dell'utente su quella distribuita. Senza regole decide la radice: `editing` è aperto, gli altri ammettono solo ciò che è permesso. Prima delle regole decide il nucleo (`DecidedBy::Core`): `read-only-mode` è sempre ammesso, `vim-mode` mai in `terminal` e in ciò che ne deriva.],
  [Il controllo], [Solo `EditorState::minor_mode_on`, che legge il ruolo sotto il lock del buffer e poi, rilasciato, la decisione sotto quello di `modes`, e risponde con `MinorModeOn`: `TurnedOn`, `AlreadyOn`, `Refused(Refusal)` o `Missing`. La primitiva `minor-mode-on` risponde ancora `t` o `nil`; `minor-mode-refusal` dà il motivo.],
  [Le richieste automatiche], [`apply_minor_rules` passa oltre un rifiuto senza messaggi, in `initialize_buffer` e in `change_major_mode`. `define-globalized-minor-mode` chiede `minor-mode-refusal` prima di TURN-ON, nei buffer aperti (`NOME--apply`) e in quelli nuovi (`NOME--enter-buffer`); lo spegnimento globale resta in tutti i buffer.],
  [I comandi], [Il comando di `define-minor-mode`, se il ruolo rifiuta, scrive il motivo nell'area dell'eco e salta il corpo; spegnere non è mai rifiutato.],
  [Permessi e revoche], [`EditorState::set_minor_policy` cambia il registro e poi, senza lock, spegne con `minor_mode_off`, e quindi con il suo hook, il modo dove è acceso e non è più ammesso. Un permesso non accende nulla: vale dalla richiesta successiva.],
  [Le regole distribuite], [`minor-mode--distributed-policy MODE POLICY ROLE` (`allow`, `deny`, `inherit`) scrive l'origine `Distributed`; i moduli la chiamano accanto al modo, prima della macro globale. Oggi sono tre permessi: `show-paren-mode` in `prompt` (`show-paren.lisp`), `visual-line-mode` in `document-view` (`visual-line.lisp`) e `vim-mode` in `view` (`vim.lisp`). Gli altri modi distribuiti non hanno regole e valgono quindi solo dove vale `editing`; `lsp-mode` tiene in più i suoi controlli sul file e sul server.],
)

Le decisioni:

+ *Un solo punto di controllo.* Comando, regola e modo globale passano tutti
  da `minor_mode_on`, così non possono rispondere in modo diverso. Il
  controllo in Lisp prima di TURN-ON serve solo a non chiamarlo, perché
  TURN-ON può usare il comando del modo, che parlerebbe.
+ *Il ruolo letto prima, fuori dal lock del registro.* Il ruolo non cambia,
  quindi leggerlo prima della decisione non lo rende vecchio, e i due lock
  non si annidano (@ordine-lock).
+ *`read-only-mode` fuori dalle regole.* Protegge il buffer e non è una
  funzione del buffer: una vista lo deve poter avere senza permessi.
+ *`vim-mode` fuori dal terminale, per il nucleo.* Nel terminale i tasti sono
  del programma (@term-editor), e `vim-mode` prenderebbe quelli che aspetta;
  chi vuole i tasti di vim per muoversi e copiare li avrà nel modo copia.
  Lo rifiuta il nucleo, prima delle regole, e nemmeno
  `set-minor-mode-policy` con `allow` lo riapre. Costo: il nome di un modo
  del Lisp scritto nel nucleo. Scartato: una regola distribuita `Revoke`,
  che una regola dell'utente rovescerebbe.

=== Dove nasce il ruolo <ruoli-creazione>

Il ruolo si dà dove il buffer è fatto. Le API di creazione hanno, oltre alla
forma posizionale di sempre, una forma a keyword (`primitives/args.rs`,
`with_keywords`): le keyword cominciano dopo gli argomenti obbligatori, al
primo simbolo che comincia con `:`, e la chiamata è letta tutta, keyword
sconosciute, ripetute, senza valore o date sia per posizione sia per nome
comprese, prima di fare qualsiasi cosa.

#ref-table(
  columns: (3.8cm, 1fr),
  header: ([Dove], [Come]),
  [`buffer-create`], [`:mode` e `:role`, `editing` per difetto. Un buffer che esiste è reso com'è, modo compreso, se `:role` manca o è il suo ruolo o uno da cui deriva (`BufferRole::derives_from`); altrimenti è un errore, perché il ruolo non può cambiare.],
  [`make-floating-window`], [`:title`, `:mode` e `:role`, `editing` per difetto; `open_floating_window` prende il ruolo.],
  [`minibuffer-read`], [`:on-change`, `:on-cancel`, `:mode`, `:key` e `:role`, `prompt` per difetto, che deve essere `prompt` o derivarne (`prompt_role`). Il reader di `*minibuffer-read-function*` è chiamato per posizione, con almeno quattro argomenti; il ruolo gli arriva come settimo solo se il suo simbolo ha la proprietà `minibuffer-reader-role`, che i due reader distribuiti hanno. Un `:role` per un reader che non la ha è un errore, prima di chiamarlo.],
  [Rust], [`open_prompt_window` dà `prompt`; `prepare_results_buffer`, e quindi occur, grep, compilazione e output della shell con produttore, `view`, e riusa solo un buffer `view`; l'output della shell senza produttore è `view`; `term-start` dà `terminal`. File, `*scratch*` e `new_file_buffer` restano `editing`.],
  [Lisp distribuito], [`completion` per `*Completions*`, anche da `completion-at-point`; `document-view` per help e manpage; `view` per Dired, buffer-list, theme-list, findings-list, log e locations di LSP, `*Messages*` e `*Backtrace*`; `editing`, esplicito, per il REPL di Risp.],
)

+ *Il ruolo al reader solo se lo chiede.* Un reader scritto prima dei ruoli
  ha al più sei parametri: un settimo lo romperebbe. Chi non dichiara di
  saper onorare un ruolo non riceve nulla, e un ruolo esplicito per lui è
  un errore anziché un ruolo ignorato in silenzio.
+ *Un buffer esistente non cambia ruolo.* `buffer-create` con un ruolo
  incompatibile segnala invece di rendere un buffer che non è quello
  chiesto; un ruolo derivato soddisfa la richiesta del genitore.

=== Ruoli e regole dalla configurazione <ruoli-configurazione>

La configurazione dell'utente definisce ruoli e regole con quattro
primitive (`primitives/modes.rs`), che leggono tutta la chiamata, keyword
comprese (`with_keywords`), prima di cambiare qualcosa.

#ref-table(
  columns: (3.8cm, 1fr),
  header: ([Primitiva], [Come]),
  [`define-buffer-role`], [`NAME :parent ROLE` registra in `RoleRegistry` (`managers/minor_policies.rs`, dentro `Modes`) un `BufferRole::Defined`. Senza `:parent` il ruolo è una radice chiusa. La stessa definizione una seconda volta non cambia nulla e rende di nuovo `NAME`; un altro genitore, anche per un ruolo distribuito, è `RoleDefinitionError::Incompatible`. Un genitore sconosciuto è rifiutato da `optional_role`, prima della registrazione.],
  [`set-minor-mode-policy`], [`MODE POLICY :role ROLE`, con `:role` obbligatorio, scrive l'origine `User` con lo stesso `EditorState::set_minor_policy` delle regole distribuite: `deny` spegne con l'hook dove il modo non è più ammesso, `allow` vale dalla richiesta successiva, `inherit` toglie la regola dell'utente per quel ruolo.],
  [`minor-mode-allowed-p`], [`MODE &optional BUFFER &key :role`: la stessa `minor_decision` di `minor_mode_on`, per il ruolo di un buffer o per un ruolo dato.],
  [`buffer-role`], [Rende anche i ruoli definiti, per nome.],
)

+ *Il lignaggio dentro il ruolo.* Un ruolo definito porta con sé nome e
  genitore (`DefinedRole`), internati una volta per processo e quindi
  `&'static`: `BufferRole` resta `Copy`, `lineage` e `derives_from` non
  chiedono nulla al registro e non prendono lock, e un ruolo letto dal
  buffer non può diventare vecchio, perché una definizione non cambia
  mai. Il registro serve solo a trovare un ruolo per nome; due editor
  (o due test) che definiscono lo stesso nome con genitori diversi hanno
  due definizioni distinte, una per registro. La memoria internata è
  una voce per definizione distinta.
+ *Ridefinizione identica, non sostituzione.* Ricaricare `init.lisp` deve
  funzionare; cambiare genitore a un ruolo che i buffer aperti hanno già
  cambierebbe le loro regole senza che nessuno l'abbia chiesto, quindi è
  un errore.
+ *`inherit` dell'utente toglie la sua regola.* È lo stesso significato
  che ha per la regola distribuita: dopo, per quel ruolo decide la regola
  distribuita, se c'è, altrimenti il ruolo genitore. Per escludere un
  modo che l'editor permette si usa `deny`.

== Due lessici sullo stesso testo <lessici>

Il testo di un buffer viene letto in due modi diversi, per due domande diverse.

#canvas(height: 4.6cm)[
  #node(8.1cm, 0.5cm, 6.0cm, 0.8cm, [testo del buffer (versione N)], fill: paper)
  #carrow((6.5cm, 0.9cm), (4.0cm, 1.6cm))
  #carrow((9.7cm, 0.9cm), (12.2cm, 1.6cm))
  #node(4.0cm, 2.1cm, 7.2cm, 1.0cm, [#strong[grammatica] (`modes/grammar.rs`)\ «che aspetto ha?» --- regex, riga per riga])
  #node(12.2cm, 2.1cm, 7.2cm, 1.0cm, [#strong[tabella sintattica] (`modes/syntax_table.rs`)\ «che cosa è?» --- carattere per carattere])
  #node(4.0cm, 3.7cm, 7.2cm, 0.9cm, [`Highlighter` → `SyntaxCache` → facce sullo schermo], fill: accent.lighten(90%))
  #node(12.2cm, 3.7cm, 7.2cm, 0.9cm, [`Prescanner` → `ScanCache` → `forward-sexp`,\ indentazione, `syntax-ppss`, `electric-pair`], fill: accent.lighten(90%))
  #carrow((4.0cm, 2.6cm), (4.0cm, 3.25cm))
  #carrow((12.2cm, 2.6cm), (12.2cm, 3.25cm))
]

Le due descrizioni sono indipendenti: aggiungere una forma di stringa a un modo
significa aggiungerla in entrambe. I file sono divisi allo stesso modo: le
strutture in `modes/grammar.rs` e in `modes/syntax_table.rs`, e le primitive in
`primitives/grammar.rs`, che dichiara la grammatica (`add-syntax-rule`,
`add-syntax-region`), e in `primitives/syntax_table.rs`, che dichiara la
tabella e dà le risposte dello scanner (`syntax-ppss`, `balance-point`,
`bounds-of-enclosing-list`); `make-mode`, gli hook e `add-auto-mode` sono in
`primitives/modes.rs`.

=== La grammatica <grammatica>

La #emph[grammatica] colora una riga alla volta portando uno stato da una riga
all'altra: lo stato è la pila delle regioni aperte (un commento a blocchi che
continua, una stringa su più righe). Colorare la riga 5000 richiede solo lo
stato all'inizio della riga 5000, che la cache conserva; dopo una modifica si
ricolora dalla riga modificata in giù. In ogni riga tutti i modelli attivi sono
provati insieme e #emph[vince la corrispondenza più a sinistra]; a parità di
posizione le regioni vengono prima delle regole. Così `// this /* is not` è un
commento di riga e non apre un commento a blocchi. Le espressioni regolari
sono quelle della crate `regex`, senza lookahead, lookbehind né
backreference: per questo una regola può colorare solo un gruppo
(`SyntaxRule::group`) e una regione può dichiarare una sequenza di escape. Se
il gruppo non prende parte alla corrispondenza non si colora nulla, e la
scansione scavalca comunque la corrispondenza intera; un gruppo che la regex
non ha è rifiutato da `add-syntax-rule`, come una regex sbagliata.
`highlight_line` colora una riga a partire dallo stato con cui vi si entra e
restituisce quello con cui se ne esce; la applica l'evidenziatore
(@lavori-editor).

Ogni passo del ciclo di `highlight_line` avanza o chiude una regione: un
inizio di regione e un escape contano solo dove corrispondono a qualcosa
(`find_nonempty`), una regola avanza almeno di un byte, e una fine vuota
chiude una delle regioni aperte, che sono in numero finito. Così il ciclo
finisce qualunque siano i pattern; `add-syntax-region` rifiuta comunque, con
una riga nel log, un inizio o un escape che corrisponde alla stringa vuota,
perché non è ciò che si voleva dire. Una fine vuota invece è ammessa: `$`
chiude la regione alla fine della riga.

`Ahead` ricorda, per ogni pattern della grammatica, la prossima corrispondenza
trovata e la posizione da cui la si è cercata. La scansione va solo in avanti,
quindi una corrispondenza che comincia dopo la posizione corrente è ancora la
prossima, e un pattern che non ha trovato nulla non troverà nulla più avanti:
un pattern è interrogato di nuovo solo quando la scansione ha superato la sua
corrispondenza. Allo stesso modo `Columns` converte i byte in colonne
contando dall'ultima conversione, non dall'inizio della riga. Una riga costa
così la sua lunghezza per il numero dei pattern, e non per il numero degli
eventi: una riga di 260 KB, che prima chiedeva 85 secondi nella build di
debug, ne chiede 0,13.

=== La tabella sintattica <tabella-sintattica>

La #emph[tabella sintattica] dice quali caratteri aprono e chiudono liste,
quali delimitano stringhe (`set-string-syntax`, anche multi-carattere come
`r#"`), quali commenti (`set-comment-syntax`) e quale carattere quota un
carattere (`set-char-quote`). Una stringa multi-carattere è uno #emph[stile]:
l'apertura, la chiusura e se una barra rovesciata vi fa da escape, come nelle
triple virgolette di Python e non in una stringa grezza. Ogni cambiamento dà
alla tabella un'edizione nuova (`SyntaxTable::edition`), con cui le fotografie
dello scanner dicono con quale tabella sono state prese (@riprendere).

== Lo scanner delle espressioni <scanner>

`modes/sexp.rs` risponde alle domande sulla struttura del testo: dove finisce
l'espressione dopo il punto (`forward-sexp`), dove comincia quella prima
(`backward-sexp`), in quale lista, stringa o commento si trova una posizione
(`syntax-ppss`, che l'indentazione e `electric-pair` usano). Contare le
parentesi non basta: in `(message "close it with )")` tre parentesi su quattro
sono testo. Lo scanner quindi fa un'analisi lessicale con quattro stati, e
conta un delimitatore solo quando lo sta leggendo come codice. Gli stati e le
transizioni:

#ref-table(
  columns: (3.6cm, 1fr, 1fr),
  header: ([Stato], [Ci si entra da `Code` quando…], [Si torna a `Code` quando…]),
  [`Code`], [--- (stato iniziale)], [---],
  [`Str { quote, start }`], [si legge un carattere di classe `StringQuote`.], [si rilegge la stessa virgoletta; un carattere `Escape` fa saltare anche il successivo.],
  [`StyledStr { style, start }`], [comincia un'apertura multi-carattere dichiarata con `set-string-syntax` (`r#"`, `"""`).], [si legge la chiusura dello stile. Una barra rovesciata fa da escape solo se lo stile lo dice: in una stringa grezza `\` è solo `\`.],
  [`Comment { style, depth, start }`], [comincia un'apertura di commento di `set-comment-syntax` (vince la più lunga).], [riga: al `\n`. Blocco: alla chiusura con `depth` 0; se lo stile è `nestable` un'altra apertura incrementa `depth`.],
)

Lo stato completo di una scansione è lo stato lessicale più una pila di
`Frame`, uno per ogni lista aperta. Il fondo della pila è il buffer stesso e
non viene mai tolto: una chiusura in più non svuota mai la pila.

#estratto("modes/sexp.rs")[
```rust
struct Frame {
    start: usize,              // inizio dell'espressione, prefisso incluso
    delimiter: usize,          // dove sta la parentesi
    children: VecDeque<Sexp>,  // le ultime `keep` espressioni completate qui
}
pub struct Scan<'a, B: BufferTrait> {
    text: &'a B, table: &'a SyntaxTable,
    pos: usize, state: State, stack: Vec<Frame>,
    prefix: Option<usize>,     // un carattere prefisso (' ` # ,) in attesa
    keep: usize,
}
```
]

`step()` fa un passo e dice se ha completato un'espressione
(`Completed(depth, Sexp)`), se ha solo consumato caratteri (`Advanced`) o se il
testo è finito (`End`). In stato `Code` l'ordine dei controlli conta:

+ Un'apertura di commento (la più lunga che corrisponde) entra in `Comment` e
  scarta un prefisso in attesa. Un commento, a blocchi o di riga, non è
  un'espressione: si passa come uno spazio, come in Emacs con
  `parse-sexp-ignore-comments`. Fino alla correzione di SIN-9 un commento a
  blocchi completato contava come espressione, e `forward-sexp` si fermava
  alla sua fine, mentre uno di riga si passava.
+ Un'apertura di stringa multi-carattere viene prima dei caratteri singoli,
  perché contiene virgolette che altrimenti aprirebbero una stringa normale.
+ Un letterale di carattere (`'a'`, `'"'`) è un'unica espressione. Il `'` non ha
  una classe fissa: apre un carattere in `'a'`, una lifetime in `'static`, un
  apostrofo nella prosa; lo decide `SyntaxTable::char_literal_at` guardando ciò
  che segue.
+ Poi la classe del carattere: `Open` mette un `Frame` sulla pila; `Close` toglie
  quello in cima e completa la lista. Una chiusura che non corrisponde
  all'apertura chiude lo stesso, e una chiusura senza niente di aperto è testo:
  un file è sbilanciato per tutto il tempo in cui lo si scrive, e uno scanner
  che si fermasse lì sarebbe inutile proprio quando serve. `StringQuote` entra in
  `Str`; `Escape` salta due caratteri; `Prefix` ricorda la posizione del primo
  prefisso di una serie (`#'foo` comincia al `#`); `Symbol` consuma l'intera
  serie di costituenti e completa un'espressione; `Punctuation` avanza, e uno
  spazio stacca un prefisso in attesa.

Ogni espressione completata entra nei `children` del frame in cima, che ne
tiene al massimo `keep`. È il limite che rende la scansione economica:
`backward-sexp` con un conteggio N ha bisogno solo delle ultime N.

#ref-table(
  columns: (4.0cm, 1fr),
  header: ([Funzione], [Come usa la scansione]),
  [`forward(from, n)`], [Scansione fino a `from`, poi passi finché non si completano `n` espressioni #emph[alla profondità di `from`] che finiscono dopo `from`; se il testo, o la lista di `from`, finisce prima, il punto non si muove: la fine di una lista non è un passaggio verso la successiva. Da dentro un simbolo il primo è il simbolo stesso: il passo che porta la scansione a `from` lo completa, e `run_to` lo restituisce.],
  [`backward(from, n)`], [Scansione fino a `from` con `keep = n`; il frame rimasto aperto è la lista in cui si trova il punto, e i suoi `children` sono i fratelli prima del punto. Restituisce l'inizio dell'N-esimo dal fondo, prefisso incluso.],
  [`down(from)`], [Scansione finché la profondità non supera quella di partenza: il punto è appena entrato in una lista. Si ferma con `None` quando scende sotto quella di partenza: oltre la fine della lista di `from` una lista più profonda sarebbe annidata in una che segue.],
  [`context_at(pos)`], [Scansione fino a `pos`, poi `context()`: profondità, inizio e delimitatore della lista più interna, inizio della stringa o del commento in corso. È ciò che restituisce `syntax-ppss`.],
  [`balance_point(pos)`], [La prima posizione dopo `pos` in cui tutte le liste aperte in `pos` sono chiuse. Non chiede se il buffer è bilanciato alla fine: una funzione chiusa resta chiusa anche se quella sotto è ancora da finire.],
  [`enclosing(pos)`], [La lista più interna che contiene `pos`, per intero (fino alla fine del testo se non è chiusa); `None` al livello zero.],
  [`pairing(point, reach)`], [Il delimitatore accanto al punto, se è codice, con quello che gli corrisponde e se sono dello stesso tipo: per un'apertura, passi finché la pila non torna alla sua profondità; per una chiusura, il frame in cima. Non legge più di `reach` caratteri per parte (@evidenziazioni).],
  [`pairing_under(at, reach)`], [Lo stesso per il solo carattere in `at`, apertura o chiusura: il carattere sotto il cursore nello stato Normal di Vim (@evidenziazioni).],
)

=== Riprendere da metà: `Resume` e il `Prescanner` <riprendere>

Andare all'indietro non si può fare localmente: se una `)` prima del punto sia
codice o testo dipende da tutto ciò che la precede, perché una stringa aperta
duecento righe sopra la rende testo. Quindi ogni scansione va in avanti, e può
cominciare solo in una posizione di cui si conosce lo stato: l'inizio del
buffer, o un `Resume`, una fotografia dello stato presa prima, che
`Scan::begin` accetta:

#estratto("modes/sexp.rs")[
```rust
pub struct Resume { pos: usize, state: State, stack: Vec<Frame>, prefix: Option<usize> }
pub fn begin(text, table, before: usize, resume: Option<&Resume>, keep: usize) -> Self {
    if let Some(from) = resume.filter(|from| from.pos <= before) {
        return Self { pos: from.pos, state: from.state.clone(),
                      stack: from.stack.clone(), .. };          // riprende da lì
    }
    Self { pos: 0, state: State::Code,
           stack: vec![Frame { start: 0, delimiter: 0, .. }], .. }  // dall'inizio
}
```
]

Il controllo `from.pos <= before` è l'intero argomento di sicurezza: una
fotografia è solo una scorciatoia per arrivare a una posizione, mai un
sostituto. Una fotografia sbagliata o troppo avanti costa una scansione
completa, non una risposta sbagliata. Le fotografie sono prese senza i
`children` dei frame, che dipendono da `keep`: per questo `backward` non
riprende mai e scansiona sempre dall'inizio del buffer.

Le fotografie le produce il `Prescanner`, un lavoro di sfondo come
l'evidenziatore, in `jobs/prescan.rs` (@lavori-editor). Ne prende una ogni
`LINES_PER_CHECKPOINT` (64) righe, all'inizio delle righe 64, 128, 192…
(`checkpoint_line`), e le salva nella `ScanCache` del buffer insieme alla
versione del testo, al nome del modo e all'edizione della tabella con cui le ha
prese. Una fotografia presa con un'altra tabella sarebbe una risposta sbagliata
che sembra giusta, e per questo modo ed edizione sono controllati. Dopo una
modifica alla riga L, `invalidate_from` tiene le fotografie delle righe fino a L
(lo stato all'ingresso di una riga dipende solo dal testo prima) e scarta le
altre; `record` accetta solo la fotografia successiva all'ultima valida.
`Buffer::scan_resume(pos, table)` sceglie quella della riga multipla di 64 più
vicina sotto `pos`, se versione, modo ed edizione corrispondono. A differenza
dell'evidenziatore, il `Prescanner` scandisce con il lock di lettura del buffer
preso.

Lo scanner è una funzione pura del testo, della tabella e di una posizione:
`sexp_tests` lo prova con tabelle costruite in Rust, senza buffer né registro
dei modi, e poi che un modo sa dire tutto ciò da Lisp; `balance_point_tests`,
`char_quote_tests` e `raw_string_tests` lo provano come lo incontra un utente,
con `electric-pair`, e `scan_cache_tests` prova le fotografie.

== Facce e temi <facce>

Una faccia è un `Face(u32)`: un indice in un registro globale. Le prime 33 sono
predefinite, nell'ordine di `Face::BUILT_IN` (`default`, `region`, `mode-line`,
`mode-line-inactive`, `window-separator`, `keyword`, `type`, `string`,
`comment`, `function`, `builtin`, `line-number`, `line-number-current`,
`replace-match`, `lazy-highlight`, `show-paren-match`, `show-paren-mismatch`,
`trailing-whitespace`, `minibuffer-prompt`, `hl-line`,
`fill-column-indicator`, le otto delle segnalazioni, da `finding-error` a
`finding-hint-sign`, `truncation-indicator`, e le tre della barra delle tab,
`tab-bar`, `tab-bar-tab` e `tab-bar-tab-inactive`); un modulo
crea una faccia nuova semplicemente nominandola (`'doc-comment` in
`rust-mode.lisp`) e le dà un aspetto con `set-face`. Il `Theme` in `Runtime`
associa a ogni faccia uno `Style` (colori di primo piano e sfondo, grassetto,
attenuato, corsivo, sottolineato --- con il suo stile, `UnderlineStyle`, e il
suo colore ---, inverso, barrato, lampeggiante, invisibile), in un vettore
indicizzato dalla faccia: una faccia oltre la fine si disegna semplice. I
colori sono richieste --- un nome o `#rrggbb` (`Color::parse`, che accetta
solo cifre esadecimali prima di tagliare la stringa) --- e il front-end decide
come approssimarli (@tui); i sedici nomi
convenzionali stanno in `NAMED_COLORS`, nell'ordine della tavolozza dei
terminali. Un `Color` è un RGB o un indice dei 256 di xterm,
`Color::Indexed`, che il Lisp non scrive: dove serve un RGB, `Theme::rgb` dà
per un indice quello dei sedici colori del tema --- per default quelli di
xterm, `XTERM_COLORS`, che `set_palette` ridefinisce --- poi quello del cubo e
dei grigi di xterm. Un'evidenziazione può portare uno stile scritto dentro,
`Highlight::style`, che si disegna al posto di quello della faccia senza
passare dal registro (@term-schermo). Il tema predefinito usa quei colori, il video inverso dove una cosa
deve vedersi su ogni sfondo (la regione, la riga di stato, `replace-match`),
numeri di riga attenuati e una riga di stato inattiva grigia; le
corrispondenze di una ricerca su fondo ciano, le parentesi su fondo blu, o
magenta quando non corrispondono, gli spazi a fine riga su fondo rosso
(@evidenziazioni), le segnalazioni sottolineate, in rosso, giallo e ciano, con
i segni in grassetto (@segnalazioni-schermo). Le tre facce della barra delle
tab non hanno stile nel tema predefinito: una che nessun tema nomina si
disegna come quella della riga di stato (@barra-tab). Tutto questo sta
in `ui/faces.rs`; le primitive sono in `primitives/theme.rs`.

== Le decisioni <decisioni-modi>

+ *Una riga alla volta, con uno stato portato da una riga all'altra.* Un
  commento aperto alla riga 10 e chiuso alla 40 colora tutto ciò che sta in
  mezzo, quindi una riga non si colora da sola. I modelli sul buffer intero
  sarebbero corretti, ma non incrementali: una corrispondenza può cominciare
  arbitrariamente lontano. Con lo stato all'ingresso di ogni riga in una cache,
  ricolorare dopo una modifica costa quanto la modifica, non quanto il file.
+ *Vince la corrispondenza più a sinistra.* Tutti i modelli attivi si provano
  insieme, in un solo passaggio da sinistra a destra. Scartato: prima le
  regioni, poi le regole, che è l'implementazione ovvia ed è sbagliata: in
  `// this /* is not` aprirebbe un commento a blocchi che inghiotte il resto del
  file.
+ *Niente lookahead: gruppi ed escape.* `regex` non ha lookahead, lookbehind né
  backreference, ed è così che garantisce un tempo lineare. Ciò che
  servirebbero a fare lo fanno `SyntaxRule::group`, che colora il nome di una
  chiamata senza la parentesi che lo segue, e `SyntaxRegion::escape`, che dice
  alla regione che cosa, simile alla fine, non lo è.
+ *Due lessici, ciascuno per la sua domanda.* La grammatica dice che aspetto ha
  il testo, a regex e riga per riga; la tabella che cosa è, carattere per
  carattere. Un modo dichiara una forma in tutti e due.
+ *Le forme del linguaggio si dichiarano nella tabella, non in chi la legge.*
  Commenti a blocchi, letterali di carattere e stringhe grezze hanno avuto lo
  stesso difetto: la grammatica conosceva una costruzione che la tabella
  ignorava, e un delimitatore dentro di essa contava. Dichiarata nella tabella,
  la forma vale per chiunque la legga: `forward-sexp`, l'indentazione,
  `syntax-ppss`, `electric-pair`. Scartato: correggere `electric-pair`.
+ *Le stringhe multi-carattere sono stili, non classi.* La classe
  `StringQuote` dice «questo carattere apre una stringa e lo stesso la chiude»,
  che vale per le virgolette doppie e per nient'altro: una stringa grezza di Rust
  apre con tre caratteri e chiude con due, una di Python apre con tre, e il
  primo è già una virgoletta. Vince l'apertura più lunga, così quella di una
  stringa grezza vince sulla virgoletta con cui comincia, e lo stile si prova
  prima delle classi.
+ *Il quote dei caratteri è una regola che guarda avanti, non una classe.* `'`
  quota un carattere in `'a'`, apre una lifetime in `'static` ed è un apostrofo
  nella prosa, mentre una classe dice che cosa un carattere è una volta per
  tutte. Come `StringQuote` inghiottirebbe il file dalla prima lifetime; come
  `Escape` mangerebbe la virgoletta che chiude `"it's"`, perché gli escape
  valgono anche nelle stringhe. Un letterale è tale solo se si chiude dopo un
  carattere, con o senza escape.
+ *Si conta un delimitatore solo quando lo si legge come codice.* In
  `(message "close it with )")` tre parentesi su quattro sono testo, e una
  risposta che non sa dove stanno stringhe e commenti non fallisce: sposta il
  cursore in un punto strano, in silenzio. Per questo lo scanner fa un'analisi
  lessicale invece di contare.
+ *Sempre in avanti, da uno stato noto.* Andare avanti si potrebbe fare
  localmente, all'indietro no: se una `)` prima del punto sia codice dipende da
  tutto ciò che la precede, e gli stessi caratteri letti da destra sono
  ambigui. Le due direzioni fanno lo stesso lessico in avanti, dall'inizio del
  buffer o da una fotografia.
+ *Una sola porta per l'inizio di una scansione.* `Scan::begin` è il solo punto
  che sceglie dove una scansione comincia, e la cache arriva lì: i movimenti
  sono la stessa scansione con domande diverse, e nessuno è cambiato per
  diventare economico. Una fotografia oltre la domanda si ignora: è una
  scorciatoia, mai un sostituto, e una che non va bene costa una scansione
  intera, non una risposta sbagliata.
+ *La fotografia è lo stato intero.* Ricordare solo la profondità sarebbe
  tentante, ma una `)` è una chiusura o un carattere di una stringa secondo ciò
  che la scansione sta leggendo, e quanto arriva una lista dipende da dove era
  la sua apertura: una scansione ripresa da una profondità risponderebbe a
  `syntax-ppss` con posizioni inventate. Lo stato è piccolo, e tenerlo intero è
  la sola versione giusta.
+ *Senza i figli dei frame, e `backward` non riprende.* I figli sono ciò che
  legge `backward-sexp`, e quanti se ne tengono dipende dal `keep` di chi ha
  avviato la scansione: una fotografia presa con un `keep` risponderebbe in
  silenzio a un'altra domanda con un altro. Una scansione ripresa conosce la
  forma delle liste in cui è, non ciò che vi ha passato.
+ *Il punto di equilibrio, non il bilancio del buffer.* `electric-pair`, visto
  un `{`, deve sapere se ha già una chiusura. Chiedere se la lista più interna è
  chiusa sbaglia: un `{` nuovo in un blocco già chiuso sembra aver preso la
  chiusura di fuori, e la coppia si rifiuta dove serve. Chiedere se il buffer
  intero è bilanciato sbaglia: ciò che si sta scrivendo sotto tiene la
  profondità sopra zero alla fine, e un `{` con la chiusura alla riga dopo
  risulta aperto. `balance_point` chiede se la profondità torna a zero più
  avanti, e si ferma al primo punto di equilibrio: da dentro una funzione,
  decine di righe e non migliaia.
+ *Un file sbilanciato si scandisce lo stesso.* Una chiusura che non
  corrisponde all'apertura la chiude lo stesso, e una chiusura senza niente di
  aperto è testo: un file è sbilanciato per tutto il tempo in cui lo si scrive,
  e uno scanner che si fermasse lì sarebbe inutile proprio quando serve. Il
  frame più esterno è il buffer, e non si toglie mai.
+ *La prescansione riempie la cache, non i movimenti.* Riempirla dai movimenti
  vorrebbe il lock di scrittura del buffer sul percorso dei tasti, in mezzo al
  Lisp, per far funzionare una cache. Il lavoro di sfondo fa un pezzo limitato
  per passo, svegliato da una modifica o da una tabella che cambia, e chi legge
  prende ciò che è pronto e scandisce il resto da sé: senza una fotografia non
  sbaglia, va solo più piano.
+ *La prescansione legge sotto il lock di lettura.* L'evidenziatore copia le
  righe e lavora senza lock; lo scanner no, perché lavora in offset assoluti,
  che le fotografie registrano, e non gli si può dare una lista di righe
  staccate. Dargli il testo vuol dire dargli il buffer, che non si copia: una
  copia a ogni turno costerebbe quanto la cache risparmia. Lo rende
  accettabile la misura del lavoro:
  un turno di `LINES_PER_TURN` righe di lessico carattere per carattere, senza
  allocazioni né regex, sono microsecondi, e un lock di lettura blocca solo chi
  scrive.
+ *Le fotografie portano la versione, il modo e l'edizione della tabella.* Il
  lock si rilascia tra la scansione e il salvataggio, e nel frattempo il testo o
  il modo possono cambiare: si salva solo se sono ancora quelli letti. Una
  fotografia presa con un'altra tabella non è una scorciatoia ma una risposta
  sbagliata dall'aria giusta, e chi scandisce con un'altra tabella non la
  riceve.
+ *Gli hook e le fonti di completamento stanno nel modo.* Una variabile sarebbe
  una lista per tutti i buffer, e ciò che si completa in un buffer Lisp non è
  ciò che si completa in un elenco di directory.
+ *Una faccia è un nome, non una variante di un enum.* Ogni linguaggio vuole
  facce sue, `doc-comment` o `attribute`: con un enum chiuso, ognuna sarebbe una
  modifica qui e la ricompilazione di ogni front-end. Il nome si interna in un
  intero e non resta una stringa perché si copia in ogni evidenziazione e si
  cerca nel tema per ognuna: un indice di vettore costa meno di un confronto di
  stringhe.
+ *Il registro delle facce è globale.* Un nome significa la stessa cosa in
  ogni buffer e in ogni tema, e un registro per contesto andrebbe portato da
  `Highlight`, da `SyntaxRule` e da `Theme` senza dire nulla di più. Cresce con
  i soli nomi che il Lisp usa, e non dimentica: un tema e un'evidenziazione
  tengono una faccia per il suo id, e un nome dimenticato non si
  distinguerebbe da uno mai detto. L'id è a 32 bit: a 16, il nome nuovo dopo i
  primi 65 536 prendeva l'id di uno vecchio, e oltre l'ultimo id `intern`
  risponde con la faccia predefinita invece di riusarne uno. I nomi hanno una
  mappa accanto al vettore, così trovarne uno non scorre il registro.
  `intern` prende il lock in scrittura anche per un nome già noto: si chiama
  mentre si configura, mai mentre si disegna.
+ *Un colore è una richiesta, non un indice ANSI.* Il core non sa quanti
  colori ha il terminale, e una finestra grafica non ne ha una tavolozza: dice
  `"blue"` o `"#3a5fcd"`, e ogni front-end risponde con ciò che può mostrare.

// ===========================================================================
= Il lavoro in background <sfondo>
// ===========================================================================

Tutto il lavoro che l'editor fa lontano dal thread dei comandi passa da un solo
oggetto, il #emph[WorkManager] di `work/`: la colorazione, la prescansione, il
controllo dei file, il salvataggio automatico, i lavori Lisp, i comandi di
shell e le ricerche nei file. Il WorkManager li esegue, li elenca, li ferma e
ne misura i tempi. Non conosce l'editor: lo stato su cui un lavoro lavora è un
parametro di tipo, `C`, che nell'editor è `EditorState<B>` e nei test di
`work/` è `()`.

#key[
  *Le regole, in sei righe.*
  + *Un solo punto d'ingresso.* Il lavoro asincrono passa dal WorkManager, ha
    un nome e un `WorkId`, e si può elencare e fermare.
  + *Due forme di lavoro.* I lavori a passi girano sull'esecutore; ciò che può
    bloccarsi, un processo o il disco, ha un thread dedicato.
  + *Un passo non aspetta mai.* Fa una quantità limitata di lavoro e dice come
    proseguire.
  + *Lo scheduler misura e segnala, non interrompe.* Un passo troppo lungo
    finisce nel log; la correzione si fa a mano.
  + *Gli argomenti non portano dati.* Dicono «vai a guardare»: la fonte della
    verità è lo stato.
  + *Tutto si prova senza thread.* Il nucleo riceve l'ora da un orologio che i
    test muovono a mano.
]

Le parole: nel codice un #emph[job] (lavoro) è ciò che gira a passi, e
#emph[work] è un lavoro o un thread dedicato; #emph[worker] resta solo nei nomi
del Lisp, come `define-worker` e `worker-fuel`. Restano fuori dalla prima
regola i thread che `(spawn ...)` avvia nell'interprete, e quello breve con cui
un comando di shell fermato riceve `KILL` (@utenti-sfondo).

== Il WorkManager <work-manager>

Ce n'è uno per editor, condiviso da ogni clone di `EditorState`: clonarlo costa
un `Arc`. La figura mostra che cosa possiede; in azzurro i thread, il resto
sono dati che qualunque thread raggiunge attraverso il WorkManager.

#canvas(height: 6.4cm)[
  #group(0cm, 0.35cm, 16.2cm, 5.9cm, [`EditorState`])
  #group(0.4cm, 1.0cm, 15.4cm, 5.0cm, [WorkManager --- uno per editor, condiviso dai cloni], colour: accent)

  #node(3.1cm, 1.95cm, 4.6cm, 0.8cm, [registro: nomi, lavori, thread], fill: paper)
  #node(7.65cm, 1.95cm, 3.7cm, 0.8cm, [opzioni], fill: paper)
  #node(12.55cm, 1.95cm, 5.7cm, 0.8cm, [argomenti: contatori degli eventi], fill: paper)

  #group(0.8cm, 3.0cm, 8.9cm, 2.65cm, [esecutore])
  #node(3.3cm, 4.35cm, 4.4cm, 1.5cm, [nucleo: \ code, scadenze, sottoscrizioni, regola, misure], fill: paper)
  #node(7.6cm, 4.35cm, 3.4cm, 1.5cm, [il thread \ `w1 executor`, \ o il test], fill: accent.lighten(85%))
  #carrow((5.9cm, 4.35cm), (5.5cm, 4.35cm))

  #node(12.55cm, 3.75cm, 5.7cm, 0.8cm, [thread dedicati: handle e `Stop`], fill: accent.lighten(85%))
  #node(12.55cm, 4.95cm, 5.7cm, 0.8cm, [watchdog: osserva, raccoglie, scrive il log], fill: accent.lighten(85%))
]

I file di `work/` seguono le parti:

#ref-table(
  columns: (3.4cm, 1fr),
  header: ([File], [Che cosa contiene]),
  [`manager.rs`], [`WorkManager`, la facciata: costruzione, `start`, `submit`, `spawn`, `cancel`, le domande al registro, gli hook, `shutdown` e la modalità manuale; `Shared`, ciò che i suoi cloni condividono.],
  [`registry.rs`], [`Registry`: che cosa esiste, per numero e per nome (@registro).],
  [`executor.rs`], [`Msg`, `Executor` ed `executor_main`: la casella dei messaggi e il ciclo che guida il nucleo (@esecutore).],
  [`watchdog.rs`], [Il thread del watchdog e il suo turno (@watchdog).],
  [`core.rs`], [`Core`, il nucleo: i lavori, le code, la regola, le scadenze e le misure (@nucleo).],
  [`job.rs`], [Il contratto di un lavoro: `Job`, `Step`, `Exit`, `Wake`, `StepContext`, `Spec` e `WorkId` (@lavori).],
  [`topic.rs`], [`Topics` e `Topic`, gli argomenti (@argomenti).],
  [`threads.rs`], [I thread dedicati: `Stop`, `Lives` e `start_thread` (@thread-dedicati).],
  [`options.rs`, `report.rs`], [Le opzioni e le righe `[BKG]` del log (@misure).],
  [`clock.rs`], [`Clock`, `SystemClock` e `ManualClock` (@prove-sfondo).],
)

=== Due modalità

`WorkManager::threaded` è quello dell'editor: un thread esegue il nucleo
sull'orologio vero, da `start` a `shutdown`. `WorkManager::manual` è quello dei
test, e `editor/boot.rs` lo sceglie quando la libreria è compilata per i test
(`cfg!(test)`): nulla gira da solo, il nucleo legge un `ManualClock`, e il
lavoro avanza quando il test chiama `run_until_idle` o `run_for`
(@prove-sfondo). Il resto è uguale nelle due modalità, compreso il modo in cui
entra un lavoro.

Una chiamata al WorkManager non tocca mai il nucleo. Cambia il registro, che
risponde subito, e lascia un messaggio nella casella dell'esecutore, che lo
legge tra un passo e l'altro. Così `submit` dall'interno di un passo è sicuro
come da qualunque altro punto, anche in modalità manuale, dove l'esecutore è
il thread del test.

=== Il ciclo di vita

+ *Nasce* in `EditorState::new`, prima dei compartimenti, perché i buffer
  ricevono da lui l'argomento `buffer-changed` (@argomenti). Il `Log`
  dell'editor nasce ancora prima: le segnalazioni del WorkManager vanno lì.
+ *Parte* con `start(stato)`, appena lo stato esiste: il thread dell'esecutore
  riceve la sua copia di `EditorState`, e con lui parte il watchdog. Ciò che è
  stato sottomesso prima aspetta nella casella. In modalità manuale `start`
  non fa nulla.
+ *Riceve i lavori dell'editor*: evidenziatore e prescansione in
  `EditorState::new`, controllo dei file e salvataggio automatico in
  `create_global_env`, dopo `init.lisp`, perché il loro intervallo è
  un'impostazione (@utenti-sfondo).
+ *Termina* con `shutdown`, che l'editor espone come
  `EditorState::shutdown(entro)`. Il front-end lo chiama all'uscita, con una
  guardia che lo chiama anche quando un panic attraversa `main`
  (`ShutDownOnExit` in `src/main.rs`, con mezzo secondo di attesa).

`shutdown` procede così:

+ chiude il registro: da qui `submit` e `spawn` rispondono `None`;
+ mette `Msg::Shutdown` nella casella con il lock del registro preso, così ogni
  lavoro accettato prima è già nella casella;
+ alza lo `Stop` di ogni thread dedicato ed esegue la sua azione di sblocco;
+ se nessun thread ha preso l'esecutore, in modalità manuale o prima di
  `start`, lo chiude sul thread del chiamante, e le `exit` dei lavori ricevono
  lo stato passato a `shutdown`; altrimenti lo chiude il thread
  dell'esecutore quando legge il messaggio. Ogni lavoro esce con
  `Exit::Shutdown`;
+ sveglia il watchdog, che si ferma, e aspetta che tutti i thread siano
  finiti, al massimo per `entro`;
+ fa `join` di ciò che è finito e abbandona il resto, nominandolo nel log: un
  thread che non si ferma, un passo che non finisce;
+ chiama un'ultima volta l'hook del watchdog, che porta sul file le righe
  appena scritte.

Una seconda chiamata non fa nulla.

=== Chi parla con chi

#canvas(height: 7.4cm)[
  #lane(2.0cm, 0cm, 7.3cm, [thread dei comandi], fill: accent.lighten(85%), w: 3.2cm)
  #lane(6.6cm, 0cm, 7.3cm, [esecutore], fill: accent.lighten(85%), w: 2.6cm)
  #lane(10.9cm, 0cm, 7.3cm, [thread dedicato], fill: accent.lighten(85%), w: 2.8cm)
  #lane(14.6cm, 0cm, 7.3cm, [watchdog], fill: accent.lighten(85%), w: 2.4cm)

  #msg(2.0cm, 6.6cm, 1.2cm, [`submit(spec, lavoro)`], colour: accent)
  #self-msg(2.0cm, 1.65cm, [tasto → `emit`])
  #msg(2.0cm, 6.6cm, 2.55cm, [`Msg::Nudge`, uno per raffica], dash: "dashed")
  #self-msg(6.6cm, 2.95cm, [+20 ms: un passo])
  #msg(6.6cm, 2.0cm, 3.85cm, [callback dovuta (lavoro Lisp)])
  #msg(2.0cm, 10.9cm, 4.55cm, [`spawn("*Shell Output*", corpo)`], colour: accent)
  #msg(2.0cm, 10.9cm, 5.2cm, [`cancel`: `Stop` e azione di sblocco])
  #msg(10.9cm, 14.6cm, 5.85cm, [finito: `join`, un panic nel log], dash: "dashed")
  #msg(14.6cm, 6.6cm, 6.5cm, [osserva il passo in corso], dash: "dashed", colour: accent)
]

- *Il thread dei comandi* chiama il WorkManager: sottomette lavori, avvia
  thread dedicati, ferma, cambia opzioni. Le porte delle modifiche emettono gli
  argomenti, e una raffica di emissioni manda all'esecutore una sola sveglia.
  Le chiamate non aspettano: girano sul thread di chi chiama.
- *L'esecutore* esegue i passi uno alla volta. Un lavoro Lisp non chiama il
  suo modo: lascia una callback dovuta, che il thread dei comandi esegue tra un
  comando e l'altro (@utenti-sfondo).
- *Un thread dedicato* lavora per conto suo, e si ferma con lo `Stop` e con
  l'azione che lo sblocca.
- *Il watchdog* osserva il passo in corso, raccoglie i thread finiti e scrive
  il file di log, così una segnalazione arriva sul file anche quando ciò che
  segnala è bloccato.

== I lavori <lavori>

Un lavoro implementa `Job<C>`:

#estratto("work/job.rs")[
```rust
pub trait Job<C>: Send + 'static {
    fn step(&mut self, cx: &mut StepContext<'_, C>) -> Result<Step, JobError>;
    fn exit(&mut self, _state: &C, _why: Exit) {}
}
```
]

Lo `StepContext` porta lo stato (`state`), il motivo del passo (`woken_by`:
`Start`, `Turn`, `Event` o `Timer`) e il numero del lavoro (`id`). Con
`cx.worked(unità, su_che_cosa)` il passo dichiara quanto ha fatto, e con
`cx.subscribe(argomenti)` cambia gli argomenti che lo svegliano. Il passo
risponde con un `Step`:

#ref-table(
  columns: (3.0cm, 1fr),
  header: ([`Step`], [Quando viene il passo successivo]),
  [`Continue`], [c'è altro da fare: il lavoro torna in fondo alla sua coda, e se nessun altro è pronto riparte subito],
  [`Sleep(d)`], [dopo `d`; gli eventi nel frattempo non lo svegliano, ma il passo dopo vede lo stato che annunciavano],
  [`Wait`], [al prossimo evento di uno dei suoi argomenti],
  [`WaitAtMost(d)`], [al prossimo evento, o dopo `d` al più tardi],
  [`Done`], [mai: il lavoro ha finito],
)

Le regole di un passo:

- *Non aspetta mai.* Niente I/O che può bloccarsi, che va su un thread
  dedicato, e niente `sleep`: chi deve aspettare lo dice nell'esito.
- *Non tiene lock da un passo all'altro.* Copia sotto lock, lavora senza, e
  salva solo se la versione non è cambiata.
- *Non guarda l'orologio per decidere quanto fare.* Divide il lavoro in unità
  dei suoi dati (righe, file, carburante) e le dichiara con `cx.worked`; il
  tempo lo misura lo scheduler.
- *Non si interrompe.* `cancel` ha effetto alla fine del passo in corso.
- *Gli errori passano dal `Result`.* Lo scheduler li scrive nel log con il nome
  del lavoro, e il lavoro esce.

Un lavoro sottomesso è pronto, o in attesa della sua scadenza se la `Spec` dice
`Start::After`. Poi passa da uno stato all'altro così:

#canvas(height: 5.3cm)[
  #node(2.0cm, 1.6cm, 2.6cm, 0.8cm, [pronto], fill: paper)
  #node(7.0cm, 1.6cm, 3.0cm, 1.0cm, [in corso \ (un passo)], fill: accent.lighten(85%))
  #group(10.3cm, 0.35cm, 5.9cm, 3.0cm, [in attesa])
  #node(13.25cm, 0.95cm, 5.0cm, 0.62cm, [di una scadenza: `Sleep`], fill: paper)
  #node(13.25cm, 1.8cm, 5.0cm, 0.62cm, [di un evento: `Wait`], fill: paper)
  #node(13.25cm, 2.65cm, 5.0cm, 0.62cm, [dell'uno o dell'altro: `WaitAtMost`], fill: paper)
  #node(7.0cm, 3.95cm, 2.6cm, 0.7cm, [uscito: `exit`], fill: paper)

  #carrow((3.3cm, 1.42cm), (5.5cm, 1.42cm), label: [scelto], dy: -0.27cm)
  #carrow((5.5cm, 1.8cm), (3.3cm, 1.8cm), label: [`Continue`], dy: 0.27cm)
  #carrow((8.5cm, 1.6cm), (10.3cm, 1.6cm), label: [attende], dy: -0.27cm)
  #carrow((7.0cm, 2.1cm), (7.0cm, 3.6cm), label: [`Done`, errore, panic], dx: 1.25cm)

  #segment((13.25cm, 3.35cm), (13.25cm, 4.75cm), colour: accent, dash: "dashed")
  #segment((13.25cm, 4.75cm), (2.0cm, 4.75cm), colour: accent, dash: "dashed")
  #arrow((2.0cm, 4.75cm), (2.0cm, 2.0cm), colour: accent, dash: "dashed")
  #note(2.3cm, 4.85cm, colour: accent)[la scadenza o l'evento lo riportano «pronto»]
]

`cancel` e `shutdown` portano a «uscito» da qualunque stato; un lavoro in corso
ci arriva alla fine del passo. Il motivo dell'uscita è un `Exit`:

#ref-table(
  columns: (3.0cm, 1fr),
  header: ([`Exit`], [Quando]),
  [`Finished`], [un passo ha risposto `Done`],
  [`Failed`], [un passo ha restituito un errore, o ha risposto `Wait` senza un argomento che possa svegliarlo],
  [`Panicked`], [un passo è andato in panic: il nucleo lo intercetta con `catch_unwind`],
  [`Cancelled`], [qualcuno l'ha fermato, o un lavoro con lo stesso nome l'ha sostituito],
  [`Shutdown`], [il WorkManager si chiude],
)

`exit` arriva una volta sola, per qualunque motivo, anche a un lavoro fermato
prima del primo passo: è il posto della pulizia, per esempio la callback
`ON-DONE` di un lavoro Lisp. Gira sull'esecutore come un passo, ed è protetta e
osservata come un passo.

Un lavoro si sottomette con una `Spec`, che ne dà il nome e il modo di
eseguirlo: `Spec::new(nome)`, poi `class`, `unit` (l'unità di `cx.worked`, come
le segnalazioni la stampano), `on` (un argomento) e `start`. Il nome è unico:
sottomettere un lavoro con un nome già preso ferma ciò che lo porta, lavoro o
thread dedicato. Il `WorkId` è un numero di tutto il processo e non si riusa:
un numero tenuto dopo la fine del suo lavoro non può nominarne un altro.

== Il nucleo <nucleo>

`Core` tiene i lavori e decide che cosa gira. Non ha un thread né un orologio
suo: chi lo guida chiama `run_once` un turno alla volta, e il nucleo legge l'ora
dal `Clock` che ha ricevuto. Un lavoro è in un solo posto alla volta (`Place`):
pronto, nella coda della sua classe; in corso; in attesa di una scadenza; in
attesa di un argomento, e forse anche di una scadenza. Un turno:

+ chiama `exit` sui lavori usciti, con lo stato che il turno porta;
+ rende pronti i lavori la cui scadenza è passata o i cui eventi sono maturi
  (`poll`), nell'ordine in cui lo sono diventati;
+ chiude le finestre di segnalazione scadute e controlla il carico
  dell'ultimo secondo (`tick`, @misure);
+ sceglie un lavoro pronto (`choose`) ed esegue un suo passo, misurato
  (`run_step`);
+ chiama `exit` sui lavori che il passo ha fatto uscire.

Mentre fa il passo, il lavoro è fuori dal nucleo: il suo record non lo
contiene, e un lavoro non può girare due volte insieme. Un lavoro fermato
durante il passo trova il record sparito quando il passo finisce, ed esce
allora. Mentre un passo o una `exit` è in corso, il nucleo lo scrive in
`Underway` (il lavoro, l'inizio e un numero d'ordine), che altri thread
leggono: il watchdog, per segnalare un passo che non finisce, e
`WorkManager::jobs`, per elencare il lavoro come in corso. È proprio quando un
passo non finisce che il nucleo non può rispondere da sé.

=== Chi passa prima

Le classi sono due. `Class::High` è per ciò che l'utente aspetta di vedere,
colore e prescansione; `Class::Normal` è il default, e vi stanno il controllo
dei file, il salvataggio automatico e tutti i lavori Lisp. Ogni classe ha la sua
coda, e un lavoro entra in fondo alla sua ogni volta che diventa pronto. Passa
prima la classe alta, ma dopo `high-steps` passi alti di fila (4 per default)
tocca a un lavoro normale pronto. La regola si conta in passi e non in tempo,
così è deterministica.

#canvas(height: 1.7cm)[
  #for (i, c) in "HHHHNHHHHNHHHHN".clusters().enumerate() {
    node(0.55cm + i * 1.08cm, 0.55cm, 0.86cm, 0.6cm,
      if c == "H" [`E`] else [`I`],
      fill: if c == "H" { accent.lighten(85%) } else { paper })
  }
  #note(0.2cm, 1.05cm)[`E` = l'evidenziatore su un file enorme, che risponde sempre `Continue`; `I` = un lavoro Lisp con `(yield 'continue)`: un passo ogni cinque.]
]

Quando l'evidenziatore ha finito, il lavoro Lisp ha l'esecutore tutto per sé.

=== Le scadenze

Un lavoro ha al più una scadenza, messa da `Sleep`, da `WaitAtMost` o da
`Start::After`, e contata dalla fine del passo: un lavoro lento non si accoda a
sé stesso, e un periodo saltato non si recupera. Nessuna scadenza va oltre un
anno (`FURTHEST`): un
`Instant` molto più lontano può non esistere, e sommarlo andrebbe in panic
sull'esecutore, fuori da ogni passo.

== Gli argomenti <argomenti>

Un argomento (`Topic`) è un evento con un nome, e non porta dati: è un
contatore. Emetterlo (`emit`) costa un incremento atomico e, se l'esecutore non
ha già una sveglia in arrivo, un `Msg::Nudge` nella sua casella; si può fare
anche con il lock di un buffer preso. Un nome si risolve una volta
(`WorkManager::topic`), e da lì l'argomento si emette senza toccare lock.

- *La sottoscrizione è persistente.* Un lavoro ha eventi in sospeso quando il
  contatore di un suo argomento ha superato l'ultimo valore che ha visto. Il
  nucleo aggiorna quel valore #emph[prima] del passo: un evento che arriva
  durante il passo resta non visto, e risveglia il lavoro.
- *Il ritardo raccoglie le raffiche.* Un lavoro in attesa diventa pronto
  `event-delay` (20 ms) dopo che il nucleo ha notato il primo evento non visto,
  e gli eventi che arrivano nel frattempo si sommano a quello. Gli eventi
  arrivati durante un passo maturano dalla fine del passo.
- *Un `Wait` senza argomenti è un errore.* Nessuno potrebbe svegliare il
  lavoro: il nucleo lo segnala, e il lavoro esce con `Exit::Failed`.
- *Un passo può cambiare i suoi argomenti* con `cx.subscribe`: è ciò a cui si
  riduce un `(yield '(wait buffer-changed))` del Lisp. Un argomento nuovo
  conta come cambiato, perché il passo che lo nomina può aver guardato lo stato
  appena prima di un'emissione.
- *Un lavoro che dorme ignora gli eventi*, senza perderli: il passo successivo
  vede lo stato che annunciavano.

Un esempio: tre tasti in 15 ms producono un solo passo, e un quarto tasto che
arriva durante il passo ne produce un secondo. Le frecce sono le emissioni, con
il valore del contatore.

#canvas(height: 2.85cm)[
  // Asse del tempo: 0,28 cm per millisecondo, da 0 a 50 ms.
  #let t(ms) = 1.0cm + ms * 0.28cm
  #arrow((t(0), 2.2cm), (t(52), 2.2cm), colour: dim)
  #for ms in (0, 10, 20, 30, 40, 50) {
    segment((t(ms), 2.12cm), (t(ms), 2.28cm), colour: dim)
    note(t(ms) - 0.2cm, 2.35cm)[#ms ms]
  }
  // Le emissioni, con il valore che il contatore assume.
  #for (ms, n) in ((0, 1), (5, 2), (10, 3), (23, 4)) {
    arrow((t(ms), 1.5cm), (t(ms), 2.15cm), colour: warm)
    note(t(ms) + 0.08cm, 1.45cm, colour: warm)[#n]
  }
  // Il ritardo: dal primo evento non visto, poi dalla fine del passo.
  #segment((t(0), 1.2cm), (t(20), 1.2cm), colour: accent, dash: "dashed")
  #segment((t(26), 1.2cm), (t(46), 1.2cm), colour: accent, dash: "dashed")
  #note(t(1), 0.82cm, colour: accent)[`event-delay`]
  // I passi.
  #note(t(20) - 0.1cm, 0.0cm)[visto = 3]
  #node(t(23), 0.62cm, 6 * 0.28cm, 0.42cm, [passo], fill: accent.lighten(85%), size: 7pt)
  #note(t(46) - 2.3cm, 0.0cm)[4 > 3: di nuovo]
  #node(t(48), 0.62cm, 4 * 0.28cm, 0.42cm, [passo], fill: accent.lighten(85%), size: 7pt)
]

L'editor emette due argomenti, dichiarati in `editor/work.rs`; il Lisp ne
emette di suoi con `emit-event`.

#ref-table(
  columns: (3.3cm, 1fr),
  header: ([Argomento], [Chi lo emette]),
  [`buffer-changed`], [`edits::changed` (le tre porte: le modifiche, undo, redo, `replace-back`), `Buffer::adopt_text`, il cambio di modo maggiore, un buffer che entra nella tabella],
  [`syntax-changed`], [`set_mode`, `edit_grammar`, `edit_syntax_table`],
)

Il modulo dei buffer non conosce lo scheduler. Il compartimento `Buffers` riceve
l'argomento `buffer-changed` già risolto e lo dà a ogni buffer che entra nella
tabella; fino ad allora un buffer ha un argomento staccato
(`Topic::detached`), che conta e non sveglia nessuno.

== L'esecutore <esecutore>

L'esecutore (`Executor`) è il nucleo con l'altro capo della casella. Lo guida il
thread `w1 executor` dell'editor, da `start` a `shutdown` (`executor_main`), o
il test in modalità manuale; il numero nel nome dei thread è quello del
WorkManager nel processo. Un turno applica i messaggi in attesa e poi esegue al
più un passo:

#estratto("work/executor.rs")[
```rust
pub(super) fn turn(&mut self, shared: &Shared<C>, state: &C) -> bool {
    self.drain();
    if self.shut {
        return false;
    }
    shared.nudged.swap(false, Ordering::AcqRel);
    let stepped = self.core.run_once(state);
    self.settle(shared);
    if stepped {
        shared.stepped();
    }
    stepped
}
```
]

Il ciclo di `executor_main` ripete i turni finché un passo va, e dorme quando
non c'è niente di pronto:

#canvas(height: 6.4cm)[
  #node(7.2cm, 0.6cm, 7.4cm, 0.8cm, [*1* #h(0.3em) dorme fino alla prossima scadenza o a un messaggio])
  #node(7.2cm, 1.85cm, 7.4cm, 0.8cm, [*2* #h(0.3em) applica i messaggi: `Submit`, `Cancel`, `Nudge`, `Shutdown`])
  #node(7.2cm, 3.1cm, 7.4cm, 0.8cm, [*3* #h(0.3em) `run_once`: uscite, scadenze ed eventi maturi, scelta])
  #node(7.2cm, 4.35cm, 7.4cm, 0.8cm, [*4* #h(0.3em) un passo: `catch_unwind`, misura, esito], fill: accent.lighten(85%))
  #node(7.2cm, 5.6cm, 7.4cm, 0.8cm, [*5* #h(0.3em) righe nel log, uscite dal registro, `after_step`])

  #carrow((7.2cm, 1.0cm), (7.2cm, 1.45cm))
  #carrow((7.2cm, 2.25cm), (7.2cm, 2.7cm))
  #carrow((7.2cm, 3.5cm), (7.2cm, 3.95cm))
  #carrow((7.2cm, 4.75cm), (7.2cm, 5.2cm))

  #segment((10.9cm, 5.6cm), (11.6cm, 5.6cm))
  #segment((11.6cm, 5.6cm), (11.6cm, 1.85cm))
  #arrow((11.6cm, 1.85cm), (10.9cm, 1.85cm))
  #note(11.8cm, 3.1cm)[un passo è andato: \ subito al turno dopo, \ le misure ogni 100 ms]

  #segment((3.5cm, 3.1cm), (2.8cm, 3.1cm))
  #segment((2.8cm, 3.1cm), (2.8cm, 0.6cm))
  #arrow((2.8cm, 0.6cm), (3.5cm, 0.6cm))
  #note(0.0cm, 1.45cm)[niente di pronto: \ pubblica le misure \ e torna a dormire]
]

- *Le sveglie non si perdono.* Il flag `nudged` dice che un `Msg::Nudge` è già
  nella casella, e fa di una raffica di emissioni una sola sveglia. Il turno lo
  abbassa con uno scambio atomico #emph[prima] che il nucleo guardi gli
  argomenti: un'emissione che il nucleo non vedrà trova il flag basso e manda
  una sveglia, e una che lo trova alto è avvenuta prima, e il nucleo la vede.
- *Dopo ogni passo, l'hook.* Quando il registro ha già tolto i lavori usciti,
  il turno chiama l'hook di `after_step`: l'editor lo usa per dire al front-end
  che lo schermo può essere cambiato (@utenti-sfondo). L'hook gira tra due
  passi, quindi è breve e non aspetta; un suo panic va nel log.
- *Le misure si pubblicano.* Le misure dei lavori passano dal nucleo al
  registro ogni `PUBLISH_EVERY` (100 ms) mentre l'esecutore è occupato, e
  prima di dormire quando non lo è; in modalità manuale, alla fine di ogni
  guida.
- *Dorme fino alla prossima cosa da fare*: la scadenza più vicina, un evento che
  matura o la chiusura di una finestra di segnalazione (`next_wakeup`), oppure
  un messaggio, se arriva prima.

== Il registro <registro>

Il registro (`Registry`, dietro il lock `registry` di `Shared`) è la risposta
del WorkManager a «che cosa esiste», data subito e senza chiedere
all'esecutore:

#ref-table(
  columns: (2.4cm, 1fr),
  header: ([Campo], [Che cosa tiene]),
  [`closed`], [vero dopo `shutdown`: da lì non entra più nulla],
  [`names`], [un solo spazio di nomi per lavori e thread: un nome indica una cosa sola, e fermarlo per nome ferma quella, qualunque sia],
  [`latest`], [il lavoro più recente sottomesso con ogni nome, finché qualcuno non lo ferma; resta anche dopo la sua fine],
  [`jobs`], [i lavori, con ciò che l'esecutore ha pubblicato di loro (`WorkInfo`)],
  [`threads`], [i thread dedicati (`Dedicated`): nome, `Stop`, handle, avvio, richiesta di stop],
)

I messaggi per l'esecutore, tranne `Msg::Nudge`, partono con il lock del
registro preso: la casella li tiene nell'ordine in cui il registro è cambiato,
e dopo `Msg::Shutdown` non ne arriva un altro. Togliere un lavoro dal registro
(`withdraw`) lascia un `Withdrawn` da completare senza lock: l'azione di
sblocco di un thread gira dopo, sul thread di chi ha chiamato `cancel`,
protetta come un passo.

Le domande che il registro risponde:

- `jobs()` elenca i lavori nell'ordine di sottomissione, con le misure
  dell'ultima pubblicazione; un lavoro che l'esecutore non ha ancora visto
  appare come è stato sottomesso. Il lavoro nel mezzo di un passo è elencato
  come in corso da ciò che dice `Underway`, perché dopo un passo che non
  finisce non si pubblica più nulla.
- `threads()` elenca i thread dedicati ancora vivi, dopo aver raccolto quelli
  finiti.
- `is_named(nome)` dice se un nome è preso. Lo usa `free_name_for_work`: un
  comando di shell prende il nome del buffer in cui scrive, e quel nome deve
  essere libero sia tra i buffer sia qui.
- `is_latest(nome, id)` dice se `id` parla ancora per il suo nome. È la domanda
  delle callback dovute (@utenti-sfondo): un lavoro finito ha ancora diritto
  alla sua `ON-DONE`, uno sostituito o fermato no.

== I thread dedicati <thread-dedicati>

Un thread dedicato serve a ciò che può bloccarsi e non si divide in passi:
leggere l'output di un processo, percorrere un albero di directory.
`WorkManager::spawn(nome, corpo)` lo avvia con il nome `w1 nome` (Linux ne
mostra 15 byte), lo mette nel registro accanto ai lavori e restituisce il suo
`WorkId`; il corpo riceve lo `Stop` e il proprio numero.

#canvas(height: 3.7cm)[
  #node(2.3cm, 1.0cm, 3.0cm, 0.8cm, [in corso], fill: accent.lighten(85%))
  #node(13.2cm, 1.0cm, 3.0cm, 0.8cm, [finito: `join`], fill: paper)
  #node(7.7cm, 2.7cm, 3.0cm, 0.8cm, [in chiusura], fill: accent.lighten(85%))
  #node(13.2cm, 2.7cm, 3.0cm, 0.8cm, [abbandonato], fill: paper)

  #carrow((3.8cm, 1.0cm), (11.7cm, 1.0cm), label: [il corpo ritorna], dy: -0.25cm)
  #carrow((3.2cm, 1.4cm), (6.2cm, 2.5cm), label: [`cancel`: `Stop` e azione], dx: -1.6cm, dy: 0.35cm)
  #carrow((9.2cm, 2.5cm), (12.2cm, 1.4cm), label: [si ferma], dx: -0.3cm, dy: -0.35cm)
  #carrow((9.2cm, 2.7cm), (11.7cm, 2.7cm), label: [allo `shutdown`], dy: 0.3cm)
  #note(5.9cm, 3.2cm, colour: warm)[dopo `stuck-step`: segnalato]
]

- *Un thread non si uccide: gli si chiede di fermarsi.* `cancel` alza lo
  `Stop`, che il corpo controlla nei punti da cui può uscire, ed esegue
  l'azione registrata con `Stop::on_cancel`, che sblocca ciò su cui il corpo
  aspetta: per un comando di shell, fermare il processo chiude la pipe che il
  corpo legge. L'azione gira una volta sola, anche se è registrata dopo la
  richiesta, e gira sul thread che chiede lo stop: deve essere breve.
- *Il `join` non blocca nessuno.* Il watchdog, e chi chiede l'elenco dei
  thread, lo fa solo sui thread che risultano finiti (`is_finished`); un panic
  nel corpo torna dal `join` e va nel log.
- *Un thread che non si ferma*, per esempio una `stat` su un disco di rete
  appeso, resta elencato come in chiusura, viene segnalato dopo `stuck-step` e,
  allo `shutdown`, abbandonato.
- *`shutdown` sa quanto aspettare.* Ogni thread del WorkManager porta una quota
  di `Lives` dall'avvio alla fine; `shutdown` aspetta che il conto torni a
  zero, al più per il tempo che gli è dato.

L'editor non chiama `spawn` direttamente. `EditorState::spawn_work` passa al
corpo l'editor, tiene il thread fuori dal thread dei comandi per tutta la sua
vita (`WorkerTurn`, @utenti-sfondo) e, quando il corpo ritorna, dice al
front-end di ridisegnare. `spawn_writer` aggiunge un buffer di uscita: il
thread prende il nome del buffer, il buffer sa chi scrive in lui prima che il
corpo possa scrivere una riga, e chiudere il buffer ferma il thread.

== Il watchdog <watchdog>

Il watchdog è un thread, `w1 watchdog`, che parte con l'esecutore, o con il
primo thread dedicato se viene prima, e si sveglia ogni `watchdog-every`
(250 ms). Guarda ciò che nessun altro può guardare: il passo in corso, che
l'esecutore non può segnalare finché ci sta dentro. Un turno (`watch_turn`):

+ raccoglie i thread dedicati finiti (`reap`), e segnala quelli ancora vivi
  `stuck-step` dopo la richiesta di stop;
+ segnala il passo in corso se dura da `stuck-step` (1 s), e di nuovo ogni volta
  che la sua durata raddoppia: 1 s, 2 s, 4 s… Un turno in ritardo segnala una
  volta sola, con la durata vera, e il segno successivo è il primo raddoppio
  oltre quella. Il numero d'ordine di `Underway` distingue un passo dal
  successivo, anche dello stesso lavoro; una `exit` che non finisce è
  segnalata allo stesso modo, «in its exit»;
+ chiama per ultimo l'hook di `after_watch`, così ciò che il turno ha
  segnalato è già in ciò che l'hook scrive.

L'editor passa ad `after_watch` la funzione `Log::flush`: il file di log si
scrive qui, e non da chi scrive una riga. In modalità manuale il watchdog non
c'è: i thread finiti si raccolgono quando il test guida il WorkManager, e il
test fa un turno del watchdog con `watch_once`.

== Misure, segnalazioni e opzioni <misure>

Il nucleo misura ogni passo: quanto è durato, quanto il lavoro ha aspettato in
coda e le unità dichiarate con `cx.worked`, da cui viene il costo per unità.
Per ogni lavoro tiene i passi, il tempo totale e il passo più lungo; per
l'esecutore, l'occupazione dell'ultimo secondo, misurata esattamente su una
finestra che scorre. Quando una misura supera la sua soglia, una riga `[BKG]`
va nel log. Nessuna segnalazione cambia ciò che un lavoro fa: un lavoro lento si
corregge a mano, con le segnalazioni come prova.

#ref-table(
  columns: (2.6cm, 5.6cm, 1fr),
  header: ([Riga], [Quando (opzione)], [Che cosa riporta]),
  [`long step`], [un passo dura più di `long-step`], [lavoro, durata, su che cosa, unità e costo per unità],
  [`late start`], [un lavoro pronto aspetta più di `late-high` o di `late-normal`], [di quanto, e dietro quale lavoro],
  [`load`], [l'esecutore è occupato per più di `busy-share` dell'ultimo secondo], [la quota, e i tre lavori che la causano],
  [`summary`], [si chiude una finestra di `summary-every` che ha contato qualcosa], [quante altre occorrenze, e la peggiore],
  [`stuck step`], [un passo o una `exit` è in corso da `stuck-step`, poi dal doppio], [lavoro e durata; la scrive il watchdog],
  [`thread`], [un thread dedicato è vivo `stuck-step` dopo la richiesta di stop, o viene abbandonato allo `shutdown`], [nome e tempo trascorso],
  [`error`, `panic`], [sempre], [lavoro e messaggio; il lavoro esce],
)

La soglia del ritardo cambia con la classe perché un lavoro normale, per
progetto, aspetta fino a `high-steps` passi alti. Per ogni coppia di lavoro e
regola la prima occorrenza va subito nel log e apre una finestra di
`summary-every`; le successive nella finestra si contano soltanto, e alla
chiusura un riepilogo dice quante erano e la peggiore. Una finestra che si
chiude vuota finisce, e la prima occorrenza dopo un periodo tranquillo va di
nuovo subito nel log. Errori e panic non hanno limite: il lavoro esce, e non
può ripeterli.

#block(breakable: false)[
```text
[BKG] long step: highlighter, 912 ms on app.min.js (3 lines, 304 ms each)
[BKG] late start: file-watcher started 230 ms late, behind highlighter (6 steps)
[BKG] load: 64% of the last second (highlighter 41%, manpage-index 20%)
[BKG] summary: highlighter, 12 more long steps in the last 10 s (worst 912 ms)
[BKG] stuck step: manpage-index running for 2.0 s
[BKG] thread: *Shell Output* still running 1000 ms after it was asked to stop
```
]

Le opzioni stanno nel WorkManager, in valori atomici che il nucleo legge a ogni
scelta: una modifica vale dal passo successivo, e chi la fa non aspetta lo
scheduler. Il Lisp le legge con `work-option` e `work-options` e le cambia con
`set-work-option`, che rifiuta un valore fuori dall'intervallo. I tempi sono in
millisecondi.

#ref-table(
  columns: (3.4cm, 1.7cm, 2.4cm, 1fr),
  header: ([Opzione], [Default], [Valori], [Che cosa regola]),
  [`high-steps`], [4], [1--1000], [passi alti di fila prima di uno normale],
  [`event-delay`], [20], [0--60 000], [il ritardo dopo il primo evento non visto],
  [`long-step`], [40], [1--3 600 000], [la soglia del passo lungo],
  [`late-high`], [40], [1--3 600 000], [la soglia del ritardo, classe alta],
  [`late-normal`], [200], [1--3 600 000], [la soglia del ritardo, classe normale],
  [`stuck-step`], [1000], [1--3 600 000], [la soglia del passo bloccato e del thread che non si ferma],
  [`busy-share`], [50 %], [1--100], [la soglia del carico],
  [`summary-every`], [10 000], [1--3 600 000], [la durata di una finestra di riepilogo],
  [`watchdog-every`], [250], [1--60 000], [ogni quanto si sveglia il watchdog],
)

`work-list` elenca ciò che è in background, lavori e thread, con stato e
misure. La pagina `background` del manuale dell'utente spiega le une e le
altre a chi scrive in Lisp.

== Gli utenti del WorkManager <utenti-sfondo>

=== I lavori dell'editor <lavori-editor>

#ref-table(
  columns: (2.8cm, 1.8cm, 4.4cm, 1fr),
  header: ([Lavoro], [Classe, unità], [Quando gira], [Che cosa fa a ogni passo]),
  [`highlighter`], [alta, righe], [a `buffer-changed` e `syntax-changed`: `Continue` finché un buffer è indietro, poi `Wait`], [colora fino a 500 righe del primo buffer indietro, partendo da quello con il focus],
  [`prescanner`], [alta, righe], [come l'evidenziatore], [porta avanti di fino a 500 righe la `ScanCache` di un buffer, con una fotografia ogni 64 (@modi)],
  [`file-watcher`], [normale, buffer], [`watch-file-interval` (3 s) dopo l'avvio e dopo ogni passo], [confronta con il disco al più 8 buffer, un file remoto con l'ultimo `Event` della sua `Watch`; ricarica o segna],
  [`auto-saver`], [normale, file], [`auto-save-interval` (30 s) dopo l'avvio e dopo ogni passo], [scrive la copia di al più 4 buffer modificati],
  [`session-saver`], [normale, scritture], [`session-save-interval` (60 s) dopo l'avvio e dopo ogni passo; lo avvia l'host], [scrive il file della sessione, se è cambiata (@memoria)],
)

Il codice è in `jobs/`: `highlighter.rs`, `prescan.rs`, `watcher.rs` e
`autosave.rs`.

Evidenziatore e prescansione sono sottomessi in `EditorState::new`: un lavoro
che aspetta un cambiamento non costa nulla. Controllo dei file e salvataggio
automatico sono sottomessi in `create_global_env`, dopo `init.lisp`, perché
l'interruttore che li spegne e il loro intervallo sono impostazioni del Lisp,
che rileggono a ogni passo. Ognuno è sottomesso una volta sola. Uno che va in
panic, nel suo `exit` con `Exit::Panicked`, chiede all'editor di sottometterne
uno nuovo (`restart_after_panic`): al più `RESTARTS` volte, 3, perché un
panic che si ripete a ogni passo non diventi un ciclo, e ogni volta l'area
messaggi dice quale lavoro si è fermato ed è ripartito, o che è spento fino al
prossimo avvio. Uno nuovo e non lo stesso: il lavoro che ha fatto il panic può
essere rimasto a metà. Un panic avvenuto con un lock dell'editor preso lo
lascia avvelenato; le porte dei compartimenti lo riprendono com'è
(`PoisonError::into_inner`) invece di far cadere anche il thread dei comandi,
che così può ancora salvare i buffer: il panic resta nel log.

Il passo dell'evidenziatore è il modello per scriverne altri:

#estratto("jobs/highlighter.rs")[
```rust
impl<B: BufferTrait> Job<EditorState<B>> for Highlighter {
    fn step(&mut self, cx: &mut StepContext<'_, EditorState<B>>) -> Result<Step, JobError> {
        match cx.state.highlight_one_turn() {
            Some((buffer, lines)) => {
                cx.worked(lines as u64, &buffer);
                Ok(Step::Continue)
            }
            None => Ok(Step::Wait),
        }
    }
}
```
]

`highlight_one_turn` copia sotto lock le righe da colorare, lo stato del
lessico all'inizio della prima e la versione del buffer; colora senza lock;
riprende il lock e salva solo se la versione, il modo e l'edizione delle
grammatiche sono ancora quelli copiati, e una cache di un altro modo o di
un'altra grammatica si ricolora dall'inizio. Un carattere digitato nel
frattempo rende inutile il turno, che il passo successivo rifà dalla riga
cambiata. Lo stesso schema regge la prescansione, che però legge le righe sotto
il lock di lettura perché la scansione è veloce (@riprendere), il controllo dei
file e il salvataggio automatico. Una riga non si divide tra due turni, ma il
suo costo cresce linearmente con la sua lunghezza (@grammatica): anche quella
di un file minificato occupa l'esecutore per un tempo breve.

Il controllo dei file confronta il timbro del file su disco (`FileStamp`,
l'istante della modifica e la lunghezza) con quello registrato quando l'editor
lo ha letto o scritto l'ultima volta. Un buffer senza modifiche si ricarica;
uno con modifiche, o che cambia mentre il file si legge, si segna come superato
(`stale`), e il salvataggio successivo chiede. Per un file remoto il timbro
trovato è quello che dice l'ultimo `Event` della sua `Watch`, e il turno non
chiede niente alla rete (@remoto-file). Il salvataggio automatico scrive
una copia del buffer, `#nome#` accanto al file o in `auto-save-directory` con il
percorso appiattito nel nome, quando la versione è cambiata dall'ultima copia;
la scrive con `write_atomically`, come un salvataggio (@file-su-disco), e un
tentativo fallito si riprova al turno dopo. È la copia che `recover-file`
rilegge.

=== I comandi di shell e le ricerche <comandi-shell>

`shell-command-start` (`primitives/shell.rs`) e la ricerca nei file
(`grep--scan`, in `primitives/occur.rs`) girano su un thread dedicato avviato
con `spawn_writer`, con il nome del buffer in cui scrivono: `*Shell Output*`, o
`<2>`, `<3>`… se il nome è preso tra i buffer o tra i lavori
(`free_name_for_work`). Il comando passa dalla shell della piattaforma
(`/bin/sh -c`, o `cmd /C`: lo `Spec` di `shell_invocation`, che
`host::local::spawn` avvia), nella directory di lavoro del buffer corrente
(@directory-di-lavoro), con l'input vuoto e stdout e stderr in una sola pipe,
che il thread legge come byte: ciò che arriva va nel buffer subito, anche una
riga non ancora finita, con ciò che non è UTF-8 sostituito e un carattere
diviso tra due letture tenuto per la successiva. Lo legge un `Lines`
(@term-righe): i colori diventano overlay, un `\r` riscrive l'ultima riga e
le altre sequenze si tolgono; `render_as_writer` lo scrive sotto il lock del
buffer, come `append_as_writer`, e la riga finale va a capo se l'ultima riga
non è vuota. Alla fine il thread aspetta il
processo e aggiunge una riga `--- exited N ---`, o `--- killed ---`; poi,
fermato o no, deve al thread dei comandi una chiamata di
`shell-command--ended` (`owe_last_call`, che a differenza di `owe_callback`
non si scarta se il lavoro non è più l'ultimo del suo nome), che esegue
`shell-command-end-functions` con il nome dell'uscita e come è finito:
`(exit N)`, `killed`, `lost` o `(error PERCHÉ)` (@hook).

Lo ferma `stop-worker` con il nome del suo buffer, o la chiusura del buffer. Il
comando gira in un gruppo di processi suo, e la richiesta raggiunge tutto ciò
che ha avviato: su Unix l'azione di sblocco manda `TERM` e `CONT` al gruppo,
con il `kill` della shell, perché la libreria standard segnala un processo e
non un gruppo, e un thread breve, `stop process`, avviato fuori dal WorkManager,
manda `KILL` due secondi dopo a ciò che resta. All'uscita quel thread se ne va
con l'editor prima del `KILL`, e per questo l'editor tiene, per riferimento
debole, i processi dei suoi comandi (`remember_child_process`): `shutdown`,
finita la sua attesa di mezzo secondo, manda `KILL` ai gruppi di quelli ancora
vivi (`kill_left_over`), e un comando che ignora `TERM` non sopravvive
all'editor. La lista è dell'editor e non del processo, così che un editor non
uccida i comandi di un altro, come in un processo di test. Tutto questo, la
lista a parte, è in `host/process.rs`, comune ai processi dialoganti
(@processi-figli). Ciò che ha lasciato il gruppo, come un demone, non viene
raggiunto, e se tiene l'output che ha ricevuto la lettura resta aperta: la riga
finale aspetta che lo lasci. `shell-command-to-string`, invece, aspetta il comando sul thread che
lo chiama e ne restituisce lo stdout. Il buffer dell'output tiene come
`Buffer::directory` quella in cui il comando è partito, anche quando è un
buffer riusato: un nome relativo che il comando stampa, o che si scrive in quel
buffer, si legge lì, e `g` in un'uscita di `compile` rilancia il comando dove
era girato. Una directory di lavoro sparita dopo `cd` è detta come tale, non con
il «No such file or directory» del sistema, che sembrerebbe parlare della
shell. La pagina `shell` del manuale dell'utente
dice che cosa vede chi li usa.

Il conteggio delle corrispondenze di una ricerca in un buffer grande gira su
un thread dedicato avviato con `spawn_work`, `isearch-count`, che non scrive
in un buffer e consegna il risultato con una callback dovuta (@conteggio).

=== I processi figli <processi-figli>

Ciò che vale per ogni processo che l'editor avvia sta in `host/`
(@smistamento), e due moduli ne sono clienti: i comandi di shell
(@comandi-shell) e i processi dialoganti (@processi-dialoganti).

- *L'avvio*: `host::local::spawn` riceve uno `Spec` --- programma, argomenti,
  directory, variabili, input in una pipe o nullo, stderr in una pipe sua o in
  quella dello stdout, e se il processo guida una sessione, un gruppo o niente
  (`Leads`) --- e ne fa il `Command` e lo avvia; restituisce il `Child` con le
  pipe che non ha unito, e l'estremità di lettura di quella unita. Le
  variabili sono l'elenco che dà `apply_environment`, con sopra quelle del
  chiamante. Il resto sta in `host/process.rs`. Su un'altra macchina lo
  stesso `Spec` va al suo agente con `spawn_remote` (@remoto-processi).
- *Il processo* è un `Process`, condiviso tra i thread che lo leggono e chi
  lo ferma: `Local`, un `Arc<Mutex<Option<Child>>>`, o `Remote`, su un'altra
  macchina. `reap` aspetta quello locale guardando a intervalli sotto il
  lock, lo toglie quando è finito e dice come con un `Ended`; `stop_process`
  e `kill` mandano i segnali sotto lo stesso lock, e non trovano niente dopo
  `reap`: un numero di processo già aspettato può essere stato dato a un
  altro.
- *Il gruppo*: `in_own_group` fa partire il processo in un gruppo che guida
  (`process_group(0)`); `stop_process` manda `TERM` e `CONT` al gruppo e,
  dal thread `stop process`, `KILL` dopo due secondi. Fuori da Unix non ci
  sono gruppi né `TERM`: il processo si uccide subito, da solo.
- *La sessione*: un processo dialogante parte invece con `in_own_session`,
  che nel figlio, tra `fork` ed `exec`, chiama `setsid`: guida una sessione
  sua e un gruppo suo, con lo stesso numero, e non ha un terminale di
  controllo. Con il solo gruppo, un figlio dell'editor che gira in un
  terminale ha quel terminale, in un gruppo che non è in primo piano: una
  shell interattiva che lo apre per il controllo dei lavori, o un programma
  che vi chiede una password, viene fermato dal sistema (`SIGTTOU`,
  `SIGTTIN`), o, peggio, se lo prende. Senza terminale sente che non ce n'è
  uno, come quando l'editor non ne ha. `setsid` è dichiarato con un
  `extern "C"` sulla libc che la libreria standard già usa, perché
  `CommandExt::setsid` non è stabile; i comandi di shell restano con il solo
  gruppo, e la pagina `shell` dice che cosa ne segue.
- *I segnali*: `signal` manda al gruppo un solo segnale di `Signal`
  (`INT`, `QUIT`, `HUP`, `TERM`, `KILL`), sotto lo stesso lock di `reap`, e
  niente dopo: un processo che lo gestisce, come una shell interattiva con
  `INT`, continua. Fuori da Unix si mandano solo `Terminate` e `Kill`, che
  uccidono il processo da solo; gli altri rispondono falso. È ciò che
  `process-signal` chiama.
- *L'uscita dell'editor*: ogni processo si registra con
  `remember_child_process`, per riferimento debole, e `kill_left_over`, alla
  fine di `shutdown`, uccide i gruppi di quelli ancora vivi. Sono dell'editor
  (`editor/runtime.rs`), come `wait_for_finishing`: `host/` non lo conosce.
  Uno remoto non si registra: lo ferma il suo agente quando la connessione si
  chiude.
- *La lettura*: `read_some` legge ciò che c'è nella pipe, fino a `BATCH`
  byte, e riprova dopo un'interruzione; `incomplete_tail` dice quanti byte in
  fondo sono l'inizio di un carattere non ancora arrivato intero.
- *Il pty*: un programma su un pty parte con `Pty::spawn` e non con `spawn`,
  e poi si ferma, si aspetta e si registra come gli altri; su Windows è un
  `Process::Job` (@term-pty).

=== I processi dialoganti <processi-dialoganti>

Un processo dialogante è un programma che resta e risponde: un server di un
linguaggio, una REPL, un filtro. `process-start` (`primitives/processes.rs`)
lo avvia sulla macchina della directory di lavoro --- qui con
`host::local::spawn` (@processi-figli), su un'altra con `spawn_remote`, che
dà canali al posto delle pipe (@remoto-processi) ---, con i suoi argomenti,
senza shell, in quella directory, in una sessione sua, con tre
pipe, o due quando `:errors merged` manda lo stderr nella pipe dello stdout;
ciò che stampa arriva a una funzione Lisp, tra un comando e l'altro. Il
mattone non sa chi parla con lui né in che lingua: cornice a parte, il
contenuto dei messaggi è affare del chiamante. La pagina `processes` dice che
cosa vede chi lo usa.

#canvas(height: 6.6cm)[
  #node(2.0cm, 1.0cm, 3.2cm, 0.9cm, [*programma* \ stdin, stdout, stderr], fill: paper)
  #node(7.0cm, 0.6cm, 3.4cm, 0.7cm, [thread `NOME` (stdout)], fill: accent.lighten(85%))
  #node(7.0cm, 1.6cm, 3.4cm, 0.7cm, [thread `NOME errors`], fill: accent.lighten(85%))
  #node(7.0cm, 3.4cm, 3.4cm, 0.7cm, [thread `NOME input`], fill: accent.lighten(85%))
  #node(11.9cm, 1.1cm, 2.6cm, 1.2cm, [`Exchange` \ coda limitata])
  #node(16.0cm, 1.1cm, 2.6cm, 1.2cm, [`tick` \ `run_process_output`], fill: accent.lighten(85%))
  #node(11.9cm, 3.4cm, 2.6cm, 0.7cm, [coda dell'ingresso])
  #node(16.0cm, 3.4cm, 2.6cm, 0.7cm, [`process-send`], fill: accent.lighten(85%))
  #carrow((3.6cm, 0.8cm), (5.3cm, 0.6cm))
  #carrow((3.6cm, 1.2cm), (5.3cm, 1.6cm))
  #carrow((5.3cm, 3.4cm), (2.6cm, 1.45cm))
  #carrow((8.7cm, 0.6cm), (10.6cm, 1.0cm), label: [`push`], dy: -0.25cm)
  #carrow((8.7cm, 1.6cm), (10.6cm, 1.3cm))
  #carrow((13.2cm, 1.1cm), (14.7cm, 1.1cm), label: [`take`], dy: -0.25cm)
  #carrow((14.7cm, 3.4cm), (13.2cm, 3.4cm), label: [`try_send`], dy: -0.25cm)
  #carrow((10.6cm, 3.4cm), (8.7cm, 3.4cm))
  #note(9.8cm, 2.35cm)[piena: il lettore aspetta, e il programma con lui]
  #note(0.2cm, 4.6cm)[la consegna: al più `PASS_DELIVERIES` (64) per passata e per 10 ms, un processo alla volta a turno;\ ogni chiamata con il suo budget (`begin_command`); l'uscita `exit` sempre per ultima, oltre i limiti della coda.\ L'ingresso non aspetta mai: una coda piena fa rispondere `nil` a `process-send`.]
]

- *I thread.* `spawn_work` avvia un thread con il nome del processo, che
  `stop-worker` e `work-list` conoscono. Dentro un `std::thread::scope` ne
  avvia altri due, `NOME errors` e `NOME input`, che vivono quanto lui: così
  `shutdown` aspetta uno solo, e niente resta indietro. Il primo legge lo
  stdout e lo taglia secondo la forma: a pezzi, come arrivano; a righe
  (`Lines`), senza `\n` né `\r\n`, con una riga oltre `MAX_LINE` consegnata a
  pezzi; a messaggi (`Frames`). Il secondo legge lo stderr, sempre a righe.
  Il terzo scrive ciò che `process-send` ha messo in coda. Quando lo stdout
  finisce, il primo aspetta il secondo, poi il processo (`reap`), poi chiude
  la coda dell'ingresso e aspetta il terzo; per ultimo mette in coda `exit`.
- *Gli errori con l'output.* Con `:errors merged` stdout e stderr sono le due
  copie dell'estremità di scrittura di una sola `std::io::pipe`, come per i
  comandi di shell (@comandi-shell), e il thread `NOME errors` non c'è: ciò che
  il programma scrive arriva nell'ordine in cui l'ha scritto, tagliato secondo
  la forma, come `output`. `host::local::spawn` lascia andare il `Command`
  subito dopo averlo avviato, perché le copie che tiene dell'estremità di scrittura non lascino
  la pipe aperta oltre la fine del processo. È ciò che serve a una shell, che
  scrive il prompt sullo stderr e l'output dei comandi sullo stdout: con due
  pipe due thread li consegnano in un ordine che nessuno sa ricostruire.
- *L'ambiente.* `:environment` aggiunge, dopo `apply_environment`, variabili
  solo di quel processo, `NOME=VALORE`, o ne toglie una, `NOME`. Su un'altra
  macchina va sopra l'ambiente di login di là, e `apply_environment` resta
  qui.
- *La cornice.* `Frames` legge un'intestazione di campi fino alla riga
  vuota, righe chiuse da `\r\n` o da `\n`, ne prende `Content-Length` senza
  badare alle maiuscole e lascia passare gli altri campi; poi aspetta il corpo
  di quella lunghezza in byte. Un'intestazione oltre `MAX_HEADER`, senza
  lunghezza o con un campo illeggibile, o un corpo oltre `MAX_MESSAGE`, è un
  errore: si consegna come `error` e il processo si ferma, perché dopo una
  cornice rotta non si sa più dove comincia la seguente. In scrittura
  `framed` mette l'intestazione davanti al testo, e l'insieme va in coda come
  una scrittura sola.
- *La coda.* L'`Exchange` di un processo tiene la coda delle consegne, al più
  `QUEUE_ENTRIES` (256) e `QUEUE_BYTES` (4 MiB), ma una coda vuota ne prende
  una di qualunque misura. Un lettore che la trova piena aspetta su una
  `Condvar`, controllando lo `Stop` ogni 50 ms: aspetta lui, e con lui il
  programma, che trova la pipe piena; l'editor no. `exit` entra oltre i
  limiti, perché nessuno aspetta dietro di lei.
- *La consegna.* `callbacks_owed` è vero finché una coda non è vuota, e
  l'host chiama `tick`, che dopo le callback dovute e i file chiama
  `run_process_output`. Una passata prende i processi con qualcosa in coda, a
  partire da uno diverso ogni volta, e consegna una cosa per processo a turno
  fino a 64 consegne o 10 ms; il resto aspetta la passata seguente. Ogni
  consegna è una chiamata `(FUNCTION NOME TIPO VALORE)` con un budget suo e
  nella directory di `with-directory` in cui il processo è partito, come una
  callback dovuta (@callback-dovute); un errore va nel log. Dopo `exit` il
  nome è libero.
- *Lo stato.* `Exchange::status` è `Running` finché `reap` non dice come è
  finito; un processo che qualcuno ha fermato (`mark_stopped`, nell'azione
  dello `Stop`) è `Killed` comunque finisca, come un comando di shell; uno
  remoto la cui connessione finisce prima di lui è `Lost`.
- *La tabella.* `EditorState::processes` tiene i processi per nome, anche
  finiti, finché un altro non prende il nome: `process-status` risponde
  ancora dopo la fine.

=== I lavori Lisp <lavori-lisp>

`define-worker` e `background-call` (`primitives/workers.rs`) sottomettono un
`LispJob` (`primitives/lisp_job.rs`): classe normale, unità il carburante,
nessun argomento finché un'attesa non ne nomina. Un passo riprende la fiber una
volta, o chiama una volta la funzione di `background-call`, e ciò che la fiber
passa a `yield` dice quando viene il passo dopo: `(yield)` dopo l'intervallo
del lavoro, 40 ms se non è dato; `(yield 'continue)` appena tocca di nuovo a
lui; `(yield '(sleep MS))`; `(yield '(wait TOPIC...))`;
`(yield '(wait-at-most MS TOPIC...))`. La tabella completa, con gli esempi, è
nella pagina `background`. Gli argomenti di un'attesa diventano del lavoro, e
restano finché un'attesa dopo non ne nomina altri: `(wait)` e
`(wait-at-most 500)` li tengono. Un altro valore vale l'attesa predefinita,
così un lavoro che passa a `yield` il suo progresso continua a funzionare; una
lista che comincia come una delle forme e non lo è, come `(sleep "soon")`, è un
errore, e il lavoro fallisce con un messaggio che dice la forma.

Ogni passo ha il suo carburante, `worker-fuel` (200 000 per default), letto
quando il lavoro parte, impostato sul thread dell'esecutore all'inizio di ogni
passo e rimesso com'era alla fine. Il carburante è per thread: un comando non
accorcia il passo di un lavoro,
e un lavoro non spende quello di un comando. Un passo che lo esaurisce finisce,
e il lavoro esce come fallito; altrimenti un `(while t)` senza `yield`
fermerebbe l'esecutore, e la colorazione con lui. Durante il passo
`WorkerTurn` segna il thread come «in background» (`in_worker`), e le
primitive che hanno senso solo sul thread dei comandi lo controllano:
`minibuffer-read` rifiuta di aprire un prompt. Un lavoro nato dentro
`with-directory` rimette la sua directory intorno a ogni passo, come il
carburante, e le sue callback la ricevono (@directory-di-lavoro).

`ON-PROGRESS` e `ON-DONE` non girano sull'esecutore: il lavoro le lascia come
callback dovute. `ON-PROGRESS` riceve il nome dopo ogni passo tranne l'ultimo.
`ON-DONE` riceve il nome e `t` per `Exit::Finished`, `nil` per `Failed` e
`Panicked`; dopo `Cancelled` e `Shutdown` non è chiamata, perché chi ha fermato
il lavoro lo sa già.

Le regole, per tutto ciò che un programma Lisp fa in background:

+ *Ciò che può durare più di un frame è un lavoro in background*, avviato da una
  chiamata che dice che cosa fare e che cosa fare alla fine; non una funzione
  che avvia qualcosa e lascia al chiamante di scoprire come è andata.
+ *Un lavoro non disegna.* Cambia lo stato, e il renderer se ne accorge: la
  fine di ogni passo gli dice di guardare.
+ *Un lavoro non suppone che l'editor sia stato fermo.* Il buffer per cui è
  partito può non esserci più, la variabile può essere cambiata, la versione
  letta può essere vecchia di due modifiche: ricontrolla prima di salvare, e ciò
  che non può ricontrollare non lo tiene.
+ *Il progresso è un segnale, non un ridisegno.* Un lavoro dice «c'è
  dell'altro»; che cosa voglia dire lo decide il modo.
+ *Il modo si tiene coerente da sé*, e chiederlo è giusto solo se il segnale
  arriva dove un modo può rispondere senza rischi: per questo le callback girano
  sul thread dei comandi, tra un comando e l'altro (@callback-dovute).
+ *Gli errori vanno nel log, non si sollevano.* Il comando che ha avviato il
  lavoro è finito da tempo, e non c'è nessuno a cui sollevarli. Un lavoro fallito
  dice comunque che è finito, perché un modo che non lo sa aspetta per sempre.
+ *Un lavoro si sostituisce, non si duplica.* Avviarne uno con un nome in uso
  ferma il vecchio, così rivalutare un modulo o premere due volte un tasto non
  fa danni; le callback in coda del vecchio si scartano, e il suo `ON-DONE` non
  viene chiamato, perché chi l'ha sostituito lo sa già.

=== Le callback dovute <callback-dovute>

Una callback chiesta da un lavoro va nella lista `owed` dell'editor
(`owe_callback`), con il nome e il numero del lavoro. Il front-end lo sa da
`next_redraw_in`, che risponde zero finché la lista non è vuota, e la esegue
chiamando `tick`, che chiama `run_owed_callbacks`:

#canvas(height: 5.8cm)[
  #lane(1.6cm, 0cm, 5.7cm, [lavoro (esecutore)], fill: accent.lighten(85%), w: 3.0cm)
  #lane(5.6cm, 0cm, 5.7cm, [`owed`])
  #lane(9.4cm, 0cm, 5.7cm, [ciclo della TUI], fill: accent.lighten(85%))
  #lane(13.3cm, 0cm, 5.7cm, [`run_owed_callbacks`], w: 3.2cm)
  #msg(1.6cm, 5.6cm, 1.2cm, [`owe_callback(nome, id, f, args)`])
  #msg(9.4cm, 5.6cm, 1.8cm, [`next_redraw_in`: `callbacks_owed()`?])
  #msg(5.6cm, 9.4cm, 2.3cm, [sì → attesa zero], dash: "dashed")
  #msg(9.4cm, 13.3cm, 2.9cm, [scade: `tick(&env)`])
  #msg(13.3cm, 5.6cm, 3.4cm, [`take` della lista intera])
  #seq-note(13.0cm, 3.7cm)[`is_latest` falso → scartata]
  #seq-note(10.2cm, 4.45cm)[altrimenti: `begin_command()` e `call_callable`;\ un errore va nel log]
]

La lista si prende intera con un solo `take` prima di eseguire qualunque
callback: una callback che ne chiede altre le aggiunge a una lista nuova, che
girerà al prossimo `tick`, e il lock non resta mai preso mentre gira il Lisp.
Una callback il cui lavoro non parla più per il suo nome (`is_latest`) si
scarta. Le altre girano con un budget di carburante proprio
(`begin_command`), sul thread che possiede l'interfaccia, tra un comando e
l'altro: possono aprire buffer, scrivere messaggi o cambiare finestra come un
comando, ma non sono comandi, e non cambiano `last-command`.

I timer di `run-with-idle-timer` misurano il tempo trascorso da quando il
front-end chiede la prossima scadenza con `next_redraw_in`. L'input azzera
l'intervallo, anche quando il tasto è soltanto l'inizio di una sequenza.
`tick` preleva i timer scaduti e rilascia il lock prima di chiamare il Lisp.
La GUI segnala l'input già in coda prima di chiamare `tick`.
Nei test il timer legge lo stesso `ManualClock` del WorkManager.

=== Quando ridisegnare

Quasi tutto ciò che è sullo schermo cambia perché l'utente ha fatto qualcosa;
ciò che cambia un lavoro no. Per questo l'editor passa al WorkManager, come hook
di `after_step`, `BackgroundChange::raise`. Alla fine di ogni passo, e quando un
thread dedicato scrive nel suo buffer o finisce (`changed_in_background`), `raise`
chiama una volta la funzione che il front-end ha registrato con
`on_background_change`, e non di nuovo finché il front-end non prende una
fotografia. La TUI la usa per svegliare il suo ciclo.

`next_redraw_in(&env, &frame)` è poi il minimo tra: la scadenza del messaggio
nell'area messaggi (`echo-message-timeout`, 5 s; `nil` non scade mai);
`TURN_INTERVAL` (40 ms, in `editor/frame.rs`) se la colorazione è in corso; il tempo che manca perché
sia passato un `TURN_INTERVAL` dall'ultima fotografia, se un lavoro ha cambiato
qualcosa da allora (`BackgroundChange::due_in`), così un lavoro che fa un passo
al millisecondo non ridisegna il terminale a ogni passo, o di un
`TERMINAL_INTERVAL` (8 ms) se è cambiata la griglia di un terminale
(`raise_soon`), così l'eco di un tasto arriva nel fotogramma seguente; il
tempo che manca perché il frame che un programma in output sincronizzato
trattiene compia `SYNC_LIMIT` (@term-disegno); zero se ci sono
callback dovute o uscite di processi da consegnare. Conta anche la prima
scadenza fra i timer di inattività, e quella del suggerimento di una sequenza
a metà (@suggerimento-prefisso). `None` vuol dire che nulla è in sospeso e il front-end può
bloccarsi sull'input. `drag_scroll_in()` aggiunge i 60 ms dello scorrimento
automatico mentre si trascina una selezione oltre il bordo di una finestra.

== Come si prova <prove-sfondo>

#ref-table(
  columns: (3.0cm, 1fr),
  header: ([Livello], [Come]),
  [Il nucleo], [`work_core_tests`: un `Core` guidato a mano su un `ManualClock`, senza thread. Un lavoro che deve durare 30 ms sposta l'orologio dall'interno del suo passo, e ogni test è esatto; un minuto di scheduler simulato richiede microsecondi.],
  [Il WorkManager], [`work_manager_tests`, `work_threads_tests` e `work_watchdog_tests`, con gli aiuti comuni di `work_support`. Quasi tutti usano la modalità manuale; i pochi con thread veri aspettano una condizione con una scadenza, mai un tempo fisso, e chiudono il WorkManager anche quando falliscono.],
  [L'editor e il Lisp], [L'editor dei test nasce in modalità manuale: i lavori girano solo con `ctx.work().run_until_idle(ctx)` o `run_for(ctx, durata)`, e i thread veri solo dove un test li vuole.],
)

Gli altri strumenti:

- *Il watchdog in modalità manuale.* Il thread del test è l'esecutore, quindi un
  test che vuole osservare un passo lo fa eseguire su un altro thread
  (`drive_elsewhere`), sposta l'orologio e chiama `watch_once`.
- *Invarianti su sequenze casuali.* `random_sequences_keep_the_invariants`
  genera sottomissioni, `cancel`, emissioni ed esiti con un generatore scritto
  nel test, a partire da semi fissi, e controlla dopo ogni operazione che ogni
  lavoro stia in un solo posto, che `exit` arrivi una volta sola e che la
  regola di `high-steps` valga.
- *Nessun thread lasciato indietro.* Su Linux,
  `shutdown_leaves_no_thread_behind` conta in `/proc` i thread che portano il
  nome del WorkManager, e dopo `shutdown` non ne trova più.
- *Gli argomenti alla fonte.* `topic_source_tests` conta ciò che ogni fonte
  emette, e segue una modifica fino al lavoro che sveglia.
- *I lavori dell'editor, un turno per chiamata.* `syntax_tests`,
  `scan_cache_tests`, `watcher_tests` e `autosave_tests` chiamano il turno di un
  lavoro e guardano ciò che ha deciso; il calcolo e il salvataggio sono funzioni
  separate (`store_turn`, `store_prescan`, `store_file_check`) perché un test
  possa cambiare il buffer tra i due. I tempi dei file si impostano invece di
  aspettarli: un test che scrivesse due volte un file sperando che l'orologio
  si sia mosso passerebbe su un filesystem lento e fallirebbe su uno veloce.
  I guasti del salvataggio automatico sono silenziosi --- una copia mai
  scritta, una riscritta a ogni giro, due file con una copia sola --- e i test
  provano il nome della copia come aritmetica, la decisione di scriverla come
  una decisione, e la sua vita ai due capi.

== Le decisioni <decisioni-sfondo>

+ *Un solo WorkManager per tutto il lavoro asincrono.* Ogni lavoro, a passi o su
  un thread, entra dalla stessa porta, ha un nome e un numero, e si può elencare
  con `work-list` e fermare con `stop-worker`. Scartato: lasciare a ogni
  sottosistema i suoi thread, che nessuno elenca né ferma e che nessuno
  aspetta all'uscita.
+ *Lavori a passi su un esecutore, e un thread dedicato per ciò che si blocca.*
  Un passo non aspetta mai; ciò che deve aspettare ha un thread suo, che il
  WorkManager avvia e conosce. Comporta che un lavoro a passi si scriva come
  una macchina che riprende da dove era rimasta. Scartato: un thread per
  lavoro, che costa uno stack ciascuno e fa girare insieme lavori che
  prendono gli stessi lock.
+ *Lo scheduler misura e segnala, non interrompe.* Un passo lungo finisce nel
  log con il suo costo per unità, e si corregge a mano. Scartati: un budget di
  tempo per passo, che renderebbe il lavoro dipendente dalla macchina e i test
  non deterministici, e l'interruzione di un passo, che Rust non sa fare in
  sicurezza. Il carburante dei lavori Lisp non è un budget di tempo: conta i
  passi del valutatore, uguali su ogni macchina.
+ *Gli argomenti non portano dati.* Un argomento dice «vai a guardare», e ciò
  che serve sta nello stato, dove nasce. Un messaggio con dati va consegnato
  uno per uno, invecchia, e quando una coda si riempie va perso: non può essere
  la fonte della verità. Un contatore costa un incremento, si emette anche
  sotto il lock di un buffer, e di una raffica fa un numero cresciuto.
+ *Il nucleo non ha thread né orologio.* Chi lo guida gli dà i turni, e l'ora
  gli arriva da un `Clock`: così si prova tutto senza thread, e in modo esatto.
  Scartato: un nucleo con il suo thread, che i test potrebbero solo aspettare.
+ *La regola delle classi si conta in passi.* Un passo normale ogni
  `high-steps` passi alti di fila, e non una quota di tempo: la regola è
  deterministica e si prova senza orologio.
+ *Il nucleo scandisce i suoi lavori invece di tenere un heap delle scadenze.*
  I lavori sono decine, non migliaia, e una scansione non può andare fuori
  passo con i lavori come un heap con voci superate. Un heap si aggiunge se le
  misure un giorno lo chiedono.
+ *Una chiamata non tocca il nucleo.* Il registro risponde subito, e il resto
  arriva all'esecutore come messaggio: così `submit` dall'interno di un passo
  non aspetta l'esecutore, che è il thread stesso che chiama. Comporta che
  registro e nucleo tengano due viste dei lavori, e che `jobs()` mostri le
  misure dell'ultima pubblicazione.
+ *Nomi unici, e il nuovo sostituisce il vecchio.* Rivalutare un modulo, o
  premere due volte lo stesso tasto, non duplica un lavoro. Le callback del
  lavoro sostituito si scartano con `is_latest`, che il registro cambia insieme
  al lavoro: due sottomissioni con lo stesso nome, o una sottomissione e uno
  stop, non possono lasciarlo a indicare il lavoro sbagliato.
+ *Un thread non si uccide: gli si chiede di fermarsi.* Rust non ha un modo
  sicuro di uccidere un thread, e uno ucciso mentre tiene il lock di un buffer
  bloccherebbe l'editor al primo accesso. Lo `Stop` e l'azione di sblocco
  coprono ogni caso tranne il thread che non controlla e non si sblocca, che
  viene segnalato e abbandonato all'uscita.
+ *`shutdown` è esplicito.* L'esecutore tiene una copia di `EditorState`, che
  contiene il WorkManager: è un ciclo di riferimenti, e `Drop` non lo rompe.
  Per questo il front-end chiama `shutdown` all'uscita, con una guardia che lo
  fa anche dopo un panic, e lo chiama anche ogni test che avvia dei thread.
+ *Il watchdog scrive il file di log.* Una scrittura che si blocca, per un
  disco pieno o una home di rete, ferma il watchdog e nessun altro, e una
  segnalazione arriva sul file anche quando ciò che segnala è bloccato. Chi
  scrive una riga nel log non scrive mai il file.
+ *Le callback dei lavori girano sul thread dei comandi.* Un lavoro non chiama
  il suo modo: lascia una nota, che il thread dei comandi legge dove leggerebbe
  un tasto. Se un lavoro chiamasse il modo, del Lisp scritto per il thread dei
  comandi girerebbe in un istante qualunque su un altro thread: a metà di un
  inserimento, dentro un hook che scorre una lista. Nessuna cura nella
  callback lo ripara, perché a essere sbagliata non è la callback.
+ *Un comando passa dalla shell.* Ciò che si scrive dopo `M-!` deve voler dire
  ciò che vorrebbe a un prompt, con pipe, redirezioni e glob. Spezzare sugli
  spazi cambierebbe `grep -r "due parole" .`, e riscrivere le regole di quoting
  di una shell darebbe una shell sottilmente diversa da quella che l'utente
  conosce.
+ *Un comando dice nel suo buffer come è finito.* Il thread ha l'`EditorState` e
  non l'ambiente Lisp: non può chiamare una callback quando il comando finisce,
  né mettere un messaggio che scade con un timer che non gira. Scrive nel buffer
  in cui scrive già una riga `--- exited 0 ---`, che è anche la sola traccia che
  resta a chi ha guardato altrove.
+ *Stdout e stderr in una pipe sola.* Arrivano nell'ordine in cui il comando li
  scrive, come a un prompt, e un errore sta accanto all'output di cui parla.
  Letti uno dopo l'altro, un comando che scrive su stderr più di quanto una pipe
  tiene prima di chiudere stdout, una build piena di avvisi, aspetterebbe un
  lettore che aspetta lui.
+ *L'output si legge come byte.* Ciò che arriva si mostra subito, anche una
  barra di avanzamento o una domanda, che non finiscono una riga. Letto come
  testo, un byte Latin-1 in un nome di file chiuderebbe la lettura, e il comando
  morirebbe della pipe chiusa sotto di lui.
+ *Un comando ha un gruppo di processi suo, e niente da leggere.* Fermarlo deve
  raggiungere ciò che ha avviato, non solo la shell: i figli terrebbero aperta
  la pipe e sopravviverebbero all'editor. Un gruppo suo è anche un gruppo a cui
  il terminale non appartiene: un comando che apre il terminale, come una
  richiesta di password, viene fermato dal sistema invece di prendere i tasti
  dell'editor, e il `CONT` dopo il `TERM` fa sì che lo senta.
+ *Un processo dialogante parte senza shell.* Un server si avvia come
  programma e argomenti: senza shell non c'è niente da quotare, e il gruppo lo
  guida il programma stesso. Scartato: passare da `/bin/sh -c` come
  `shell-command-start`, che ha senso per ciò che l'utente scrive, non per ciò
  che un modulo compone.
+ *Stdout e stderr separati, per un processo dialogante.* Sullo stdout
  viaggiano le cornici, e una riga di errore in mezzo le romperebbe; lo stderr
  arriva alla stessa funzione con il tipo `error`, sempre a righe. Scartato:
  la pipe sola dei comandi di shell, giusta per chi legge, sbagliata per chi
  interpreta.
+ *L'uscita di un processo passa da una coda limitata, consegnata a pezzi tra
  un comando e l'altro.* La funzione gira sul thread dei comandi, come una
  callback dovuta, e può fare ciò che fa un comando. Il limite della coda
  ferma il lettore, e il programma con lui, invece dell'editor; il limite di
  ogni passata, in consegne e in tempo, lascia passare il tasto seguente; il
  budget di ogni chiamata ferma una funzione che non torna. Niente si perde.
  Scartati: `owe_callback`, la cui lista non ha limiti e che lega le chiamate
  all'ultimo lavoro con quel nome; una consegna sul thread del lettore, che
  farebbe girare Lisp fuori dal thread dei comandi; scartare l'uscita quando
  la coda è piena, che romperebbe un protocollo.
+ *La cornice è in Rust.* Leggere un'intestazione e contare byte è lavoro del
  thread che legge, e così la coda tiene messaggi interi e non pezzi da
  ricomporre in Lisp, dove i byte non si vedono: una stringa Lisp conta
  caratteri, e `Content-Length` conta byte.
+ *Scrivere non aspetta.* `process-send` mette in una coda limitata, che un
  thread suo svuota nella pipe; con la coda piena risponde `nil`. Scartato:
  scrivere nella pipe dal thread dei comandi, che si bloccherebbe con un
  programma che non legge.
+ *Un nome in uso si rifiuta.* Due processi con lo stesso nome si
  confonderebbero nelle consegne e nello stato, e sostituire quello vivo, come
  fa un lavoro, spegnerebbe un server per un errore di chi chiama. Il nome si
  libera quando `exit` è stata consegnata, non prima: la funzione sa così che
  un processo con quel nome dopo è un altro.
+ *Su Windows, nessuna finestra.* Un programma da console avviato
  dall'editor grafico ne aprirebbe una sua: `CREATE_NO_WINDOW`.
+ *Un lavoro solo per la colorazione, svegliato dai cambiamenti.* Un lavoro per
  ogni modifica dovrebbe essere breve, o l'editor si inceppa, e «breve» è una
  speranza, perché dipende dal file. Un lavoro che a ogni passo fa una quantità
  limitata di lavoro è reattivo per costruzione: ciò che non ha finito è ciò con
  cui comincia il passo dopo. E accorpa da sé: venti tasti in un secondo non
  mettono in coda venti lavori, spostano venti volte lo stesso confine. Dorme
  finché un buffer o una grammatica cambiano, e un editor che non ha niente da
  colorare non lavora.
+ *Nessun lock mentre si colora.* Le righe si copiano sotto il lock, il lock si
  rilascia, si colora, e il lock si riprende per salvare. Un lavoro che colorasse
  sotto il lock bloccherebbe ogni tasto per tutto il tempo.
+ *Un risultato superato non si salva.* Il buffer può cambiare mentre il lavoro
  è in corso, e gli intervalli calcolati sul testo vecchio descrivono colonne
  che non vogliono più dire nulla: la versione si ricontrolla al momento di
  salvare, non solo all'inizio. Né un cambio di modo né una regola aggiunta
  toccano il testo, quindi la cache ricorda anche il modo e l'edizione delle
  grammatiche con cui è stata calcolata.
+ *Una sola risposta a «è indietro?».* Il lavoro lo chiede per sapere se fare
  un turno, la fotografia per sapere se il renderer può dormire: due risposte
  separate potrebbero non concordare, e il renderer dormirebbe proprio durante il
  colore che aspetta. La metà economica prima, un lock di buffer; il registro
  dei modi solo per un buffer davvero indietro, per non metterlo sul percorso di
  ogni fotografia. Un modo senza grammatica non è mai indietro, o un buffer di
  testo semplice sveglierebbe il renderer per sempre.
+ *Il controllo dei file ricarica un buffer pulito, mai uno modificato.*
  L'asimmetria è la funzionalità. Ricaricare un buffer senza modifiche non perde
  nulla, e si cambia ramo trovando le finestre già aggiornate; ricaricarne uno
  modificato perderebbe proprio ciò che questo lavoro protegge, e non lo decide
  un lavoro di sfondo: il buffer si segna, e il salvataggio chiede. Un file
  sparito non svuota il buffer, che è ora la sola copia.
+ *Pochi file per giro.* `stat` è una chiamata a un filesystem, che può
  bloccarsi, e l'esecutore che fa girare il controllo colora anche: un giro
  limitato mette tra l'utente e il suo colore al più `FILES_PER_TURN` attese.
  Non limita il danno di un solo file bloccato, su un mount di rete morto, e qui
  niente può: i rimedi sono spegnere `auto-revert-mode` in quel buffer o dare
  ai file un thread loro, che è un progetto diverso, da scegliere apposta.
+ *Il giro è un indice nei nomi.* Il cursore indica una posizione nell'elenco
  dei buffer com'è a ogni giro, quindi un buffer creato o chiuso sposta ciò che
  viene dopo. Basta a un giro la cui sola promessa è che nessuno resti indietro:
  ogni buffer si raggiunge in pochi giri, e ricordare un nome costerebbe una
  ricerca a ogni giro per un'ingiustizia che nessuno vede.
+ *Le impostazioni si leggono a ogni passo.* Gli interruttori e gli intervalli
  del controllo dei file e del salvataggio automatico si leggono a ogni passo,
  come l'attesa che segue: valgono anche quando li cambia `init.lisp`, e spenti
  parcheggiano il lavoro invece di chiuderlo, così si riaccende senza riavvio.
  Non legati valgono accesi: ciò che protegge dal perdere lavoro non va chiesto.
  I due lavori portano con sé l'ambiente, come un lavoro Lisp, perché le
  impostazioni stanno lì.
+ *Una copia, non un backup.* Un backup è il contenuto precedente del file,
  scritto una volta al primo salvataggio, e serve a chi ha rotto qualcosa e
  l'ha salvato; una copia del salvataggio automatico è il contenuto attuale del
  buffer, riscritto mentre si scrive, e serve quando l'editor si ferma senza che
  glielo si chieda, per un crash o un terminale perso. File diversi, vite
  diverse.
+ *`#nome#`, o il percorso intero in una directory.* `#nome#` accanto al file è
  la convenzione nota. Con `auto-save-directory` tutte le copie vanno lì, con il
  percorso nel nome, perché due `main.rs` di directory diverse non si
  contendano un nome: i separatori diventano `!`, come in Emacs, e `!`, `%`,
  `:` (e `\` dove non separa) si scrivono come in un URL, `%21`, `%25`,
  `%3A`, `%5C`. Emacs raddoppia il `!`, e un `!` accanto a un separatore si
  legge come quello di un altro percorso: `/a!/b` e `/a/!b` davano tutti e due
  `!a!!!b`. Così ogni carattere si scrive in un modo solo, e due percorsi non
  hanno lo stesso nome.
  Il nome non si rovescia, e non serve: il ripristino parte sempre da un
  percorso che si ha, quello del buffer o uno scritto.
+ *La versione, non il segno di modifica.* «Modificato» resta vero dal primo
  tasto al salvataggio, e un lavoro che scrivesse ogni buffer modificato a ogni
  giro riscriverebbe per sempre uno che nessuno tocca. La versione si muove solo
  con il testo: ricordare l'ultima scritta fa di «c'è qualcosa da salvare» un
  confronto tra interi.
+ *Al più quattro copie per giro.* Una scrittura costa più di uno `stat`, e
  l'esecutore colora anche. Il limite è sulle scritture, non sui buffer
  guardati: una copia dovuta non aspetta quanti altri buffer sono aperti.

// ===========================================================================
= Lo schermo <frame>
// ===========================================================================

== Finestre <finestre>

Le finestre affiancate formano un albero (`LayoutNode`): una foglia è una
`Window` (id, nome del buffer, scorrimento orizzontale e verticale, punto
proprio quando non ha il focus, larghezza del margine), un nodo interno è una
divisione orizzontale o verticale con una `Division` (`Ratio`, `FirstFixed`,
`SecondFixed`). Sopra l'albero stanno le finestre #emph[flottanti]
(`FloatingWindow`: una finestra più un rettangolo, un bordo facoltativo, un
titolo e la finestra a cui restituire il focus quando si chiude): il
minibuffer, il `*Backtrace*`, i popup dei moduli. Il rettangolo è quello
chiesto da chi l'ha aperta; dove l'ultimo frame l'ha disegnata, che la scala
del testo del suo buffer può fare più grande o più piccolo, lo dice
`drawn_rect` (@zoom).

#canvas(height: 4.8cm)[
  #node(4.0cm, 0.5cm, 4.2cm, 0.7cm, [`Split` verticale `Ratio(0.5)`], fill: paper)
  #carrow((3.0cm, 0.85cm), (1.8cm, 1.6cm))
  #carrow((5.0cm, 0.85cm), (6.0cm, 1.6cm))
  #node(1.8cm, 1.95cm, 2.6cm, 0.7cm, [`Leaf` 0: `main.rs`])
  #node(6.0cm, 1.95cm, 3.4cm, 0.7cm, [`Split` orizzontale], fill: paper)
  #carrow((5.2cm, 2.3cm), (4.6cm, 3.05cm))
  #carrow((6.8cm, 2.3cm), (7.4cm, 3.05cm))
  #node(4.4cm, 3.4cm, 2.6cm, 0.7cm, [`Leaf` 1: `lib.rs`])
  #node(7.6cm, 3.4cm, 2.8cm, 0.7cm, [`Leaf` 2: `*Occur*`])
  #rect(width: 0cm, height: 0cm)
  #place(dx: 10.2cm, dy: 0.3cm, rect(width: 5.6cm, height: 3.7cm, stroke: 0.6pt + dim))
  #place(dx: 12.9cm, dy: 0.3cm, line(start: (0cm, 0cm), end: (0cm, 3.7cm), stroke: 0.6pt + dim))
  #place(dx: 12.9cm, dy: 2.1cm, line(start: (0cm, 0cm), end: (2.9cm, 0cm), stroke: 0.6pt + dim))
  #note(10.5cm, 1.6cm)[0]
  #note(14.2cm, 0.9cm)[1]
  #note(14.2cm, 2.8cm)[2]
  #place(dx: 11.5cm, dy: 1.4cm, rect(width: 3.0cm, height: 0.9cm, fill: white, stroke: 0.8pt + accent))
  #note(11.7cm, 1.65cm, colour: accent)[flottante (minibuffer)]
  #note(0.2cm, 4.3cm)[Le foglie si dividono lo spazio; le flottanti sono disegnate sopra, con il loro rettangolo.]
]

Il compartimento `Windows` tiene l'albero, le flottanti, l'id con il focus, il
prossimo id, lo stato di un trascinamento del mouse e l'ultimo clic (per il
doppio clic entro 400 ms). Le operazioni che tolgono una finestra rispondono con
un `WindowRemoved` (`No`, `Yes`, `Refocus(id)`) che dice alla facciata se e
verso quale finestra spostare il focus.

L'albero, le flottanti e la loro geometria stanno in `ui/windows.rs`: `Rect`,
`split_rects`, che dice come una divisione taglia un rettangolo, la stessa
aritmetica per comporre e per sapere che cosa c'è sotto il puntatore, e
`SplitPath`, la strada dalla radice a una divisione, che non ha un id suo. Una
`Window` ricorda anche ciò che l'ultimo frame ha deciso per lei: il rettangolo
in cui è stata disegnata (`rect`, riga di stato compresa; vuoto se non è stata
disegnata, e allora un clic non la trova), le righe di testo (`text_height`,
nelle sue celle), le righe del frame che il testo occupa (`text_frame_rows`),
la misura delle sue celle in quelle del frame (`scale`, @zoom) e la larghezza
del margine, in colonne del frame (`gutter_width`). Li leggono i comandi di
scorrimento e il mouse, tra un frame e l'altro. `point` è il punto della finestra quando
non ha il focus, `None` per una finestra nuova, che adotta quello del buffer;
`show_mode_line` è falso per le strisce, che mostrano le righe chieste e non
una di meno.

Ogni finestra affiancata ricorda anche i buffer che ha mostrato prima, in
`history`: dal più recente, senza ripetizioni e senza quello che mostra, al più
sedici nomi (`WINDOW_HISTORY_LENGTH`). `Window::show`, da cui passa ogni cambio
di buffer, vi mette quello che lascia; `Window::rename_buffer`, che
`Windows::rename_buffer` chiama su ogni finestra, rinomina anche lì. Una
finestra nata da una divisione copia la storia della finestra divisa, come ne
copia il buffer. Le finestre del prompt e le flottanti non la usano: le une
durano una domanda, le altre si chiudono con il loro buffer.

La storia si legge con `window-history` (@primitive-finestre), su cui
`C-x <left>` e `C-x <right>` la percorrono, e serve quando un buffer si
chiude. Ogni finestra che lo mostrava, in
ogni tab (@le-tab), torna al primo buffer della sua storia che c'è ancora; se
non ce n'è, al più recente dell'editor; poi a `*scratch*`. È ciò che fa Emacs,
che chiama `switch-to-prev-buffer` sulla lista `window-prev-buffers` di ogni
finestra. `close_buffer` lo fa in tre passi:

+ dalla porta di `buffers`, i nomi che restano --- tutti tranne quello che si
  chiude e quello del minibuffer --- e il più recente dell'editor come
  ripiego: presi prima di `windows`, perché la porta di un compartimento non
  richiama la facciata (@coppie);
+ in `windows_mut`, `Windows::show_instead_of`: ogni finestra di ogni albero
  che mostrava il buffer mostra il primo nome della sua storia che resta, o il
  ripiego, e il nome chiuso esce da tutte le storie;
+ se il buffer chiuso era il corrente, il corrente diventa quello che la
  finestra con il focus mostra ora.

#figure(
  canvas(height: 3.9cm)[
    #group(0.1cm, 0.35cm, 7.0cm, 3.3cm, [prima])
    #node(3.6cm, 1.25cm, 6.4cm, 1.0cm, [nella tab «1», in vista: `notes.txt`\ storia: `main.rs`, `*scratch*`])
    #node(3.6cm, 2.75cm, 6.4cm, 1.0cm, [nella tab «rsedit», nascosta: `notes.txt`\ storia: `lib.rs`, `Cargo.toml`])

    #group(9.1cm, 0.35cm, 7.0cm, 3.3cm, [dopo `C-x k` su `notes.txt`])
    #node(12.6cm, 1.25cm, 6.4cm, 1.0cm, [nella tab «1»: `main.rs`\ storia: `*scratch*`])
    #node(12.6cm, 2.75cm, 6.4cm, 1.0cm, [nella tab «rsedit»: `lib.rs`\ storia: `Cargo.toml`])

    #carrow((6.85cm, 1.25cm), (9.35cm, 1.25cm))
    #carrow((6.85cm, 2.75cm), (9.35cm, 2.75cm))
  ],
  kind: image,
  caption: [
    Due finestre, una per tab, mostrano il buffer che si chiude. Ognuna torna
    al primo buffer della sua storia, anche quella della tab nascosta; senza
    storia tutte e due mostrerebbero il buffer più recente dell'editor, lo
    stesso per tutte.
  ],
)

Con una finestra sola il buffer di prima della finestra è quasi sempre il più
recente dell'editor; con più finestre ognuna torna al suo.

== Le tab <le-tab>

Una tab è una disposizione di finestre con un nome e dei dati. L'editor ne ha
sempre almeno una, `"1"`, quella con cui parte, e una sola è #emph[scelta]:
quella le cui finestre sono sullo schermo. Una tab non ha buffer suoi: ogni
buffer è di tutte le tab, come è di tutte le finestre. Il nucleo dà le tab, i
loro dati, tre hook, le primitive di `primitives/tabs.rs` e ciò che i
front-end disegnano nella barra (@barra-tab); che cosa una tab voglia dire --- un progetto, per esempio --- lo decide un modulo, con quelli: il modulo dei progetti ne
fa le tab dei progetti (@tab-progetti).
I comandi e i tasti sono il modulo `tabs` (@mod-tabs); tre agganci, `nil`
finché un modulo non li imposta, gli lasciano decidere quali buffer offrire,
quale shell aprire e dove compilare (@agganci-tab).

=== La struttura

Una tab si nomina con un `TabId` (`ui/tab_bar.rs`), un numero che non torna,
come quello di una finestra. Il suo nome, il suo posto e i suoi dati sono nel
compartimento `Tabs` (`managers/tabs.rs`); le sue finestre in `Windows`.

#estratto("managers/tabs.rs")[
```rust
pub struct Tabs<B: BufferTrait> {
    tabs: Vec<Tab<B>>,      // nell'ordine di tab-list
    selected: TabId,
    recent: Vec<TabId>,     // tutte, dalla scelta più recente
    next_id: usize,
}

struct Tab<B: BufferTrait> {
    id: TabId,
    name: String,
    data: HashMap<String, ELispExp<B>>,
}
```
]

L'invariante: la lista non è mai vuota, `selected` nomina una tab della lista,
due tab non hanno lo stesso nome, e un id non torna. Le operazioni rispondono
con verdetti, come quelle delle finestre. `add` rifiuta un nome vuoto o già
usato, mette la tab dopo la scelta, le dà il più piccolo numero libero quando
non ha un nome, e non la sceglie: anche le sue finestre devono venire in vista,
ed è la facciata a farlo. `remove` non toglie l'ultima tab e, se toglie quella
scelta, sceglie la più recente delle altre e lo dice (`TabRemoved::Reselect`),
perché il cambio di finestre che ne segue è della facciata. `rename`,
`move_to` e `put` sono scritture di un campo. Come `Modes`, il compartimento
conserva valori Lisp, i dati, e non li valuta.

`Windows` tiene l'albero in vista con il numero della sua tab (`tab`) e, in
`hidden`, l'albero di ogni tab nascosta con l'id della finestra che vi aveva il
focus. Gli id delle finestre sono unici in tutto l'editor: un albero nascosto
tiene i suoi, e `next_id` è uno. `switch_tab` mette da parte l'albero in vista
sotto la sua tab e prende quello della tab chiesta, o ne fa uno con una
finestra che mostra il buffer dato, per una tab appena nata; restituisce la
finestra con il focus dell'albero arrivato. `drop_tab` butta l'albero di una
tab chiusa, e restituisce i marcatori dei punti delle sue finestre, che la
facciata toglie dai loro buffer come fa per una finestra chiusa; rifiuta la tab
in vista. `rename_buffer` e `show_instead_of` passano per tutti gli alberi:
un buffer rinominato o chiuso si aggiorna nelle tab nascoste nello stesso passo
(@finestre).

Le flottanti, il trascinamento e l'ultimo clic sono del frame, non di una tab;
la tab scelta è dell'editor, la stessa per i client che guardano la stessa
sessione: una vista per sessione (@remoto-schermo).
Il cambio chiude le flottanti prima di cominciare, e interrompe un
trascinamento a metà, che nomina una finestra o una divisione dell'albero che
se ne va. Le primitive delle finestre --- `select-window`, `window-buffer`,
`delete-window`, `count-windows`, il giro di `C-x o` --- vedono solo l'albero
in vista: una finestra di una tab nascosta è come se non ci fosse, finché la
sua tab non torna.

=== I lock

`Tabs` è una foglia nell'ordine dei lock (@ordine-lock): si prende da solo, e
nessun altro lock si prende mentre lo si tiene. Non vi si fa nulla di lento:
nomi, un ordine, e dati che `tab-get` copia fuori. La facciata cambia tab in
due compartimenti, uno dopo l'altro e mai insieme. Tra i due `Windows` mostra
la tab nuova e `Tabs` nomina ancora la vecchia, come il buffer corrente, in
`Buffers`, e quello della finestra con il focus, in `Windows`, finché
`follow_focus` non li rimette d'accordo: tutto avviene sul thread dei comandi,
e la fotografia prende da `Tabs` solo i nomi, prima delle finestre, e la tab
in vista da `Windows`.

=== Il cambio di tab

`EditorState::select_tab`, in `editor/tabs.rs`, sul thread dei comandi:

+ è rifiutato mentre il prompt del minibuffer è aperto (`minibuffer_is_open`),
  e un messaggio lo dice;
+ le flottanti si chiudono, restituendo il focus come fanno chiudendosi: la
  finestra a cui lo restituirebbero è nell'albero che se ne va;
+ la finestra con il focus prende come marcatore il punto del suo buffer
  (`keep_focused_point`), come lo ha una finestra senza focus;
+ `windows_mut`: `switch_tab(nuova)`;
+ `tabs_mut`: `select(nuova)`;
+ `follow_focus` sulla finestra con il focus dell'albero arrivato: il suo
  buffer diventa corrente, e il punto torna al suo marcatore, che le modifiche
  fatte intanto dalle altre tab hanno spostato;
+ `after-select-tab-hook` gira, con `previous-tab` che nomina la tab lasciata.

Scegliere la tab già scelta non fa nulla e non fa girare l'hook.

#figure(
  canvas(height: 5.6cm)[
    #node(8.1cm, 0.55cm, 8.6cm, 0.75cm, [`select_tab("notes")`, sul thread dei comandi], fill: paper)

    #group(0.1cm, 1.9cm, 7.6cm, 3.4cm, [`Windows`])
    #node(3.9cm, 2.65cm, 7.0cm, 0.7cm, [in vista: l'albero di «1» e il suo focus])
    #node(3.9cm, 3.6cm, 7.0cm, 0.7cm, [`hidden`: «rsedit» → un albero e il suo focus])
    #node(3.9cm, 4.55cm, 7.0cm, 0.7cm, [`hidden`: «notes» → un albero e il suo focus])

    #group(8.3cm, 1.9cm, 4.3cm, 3.4cm, [`Tabs`])
    #node(10.45cm, 2.65cm, 3.7cm, 0.7cm, [«1», «rsedit», «notes»])
    #node(10.45cm, 3.6cm, 3.7cm, 0.7cm, [scelta: «1»])
    #node(10.45cm, 4.55cm, 3.7cm, 0.7cm, [i dati di ogni tab])

    #group(13.2cm, 1.9cm, 2.9cm, 3.4cm, [`Buffers`])
    #node(14.65cm, 3.6cm, 2.4cm, 0.9cm, [il buffer\ corrente])

    #carrow((5.2cm, 0.95cm), (3.9cm, 2.25cm), label: [4. `switch_tab`], dx: -38pt)
    #carrow((9.6cm, 0.95cm), (10.45cm, 2.25cm), label: [5. `select`], dx: 22pt)
    #carrow((12.0cm, 0.95cm), (14.65cm, 3.15cm), label: [6. `follow_focus`], dx: 54pt, dy: -20pt)
  ],
  kind: image,
  caption: [
    Il cambio di tab: la facciata prende un lock alla volta, le finestre, poi
    le tab, poi la tabella dei buffer. Le finestre delle tab nascoste stanno in
    `Windows`, accanto a quelle in vista, e non in `Tabs`: così rinominare e
    chiudere un buffer le aggiornano sotto il lock che già prendono.
  ],
)

Creare una tab, `make_tab`: con il prompt aperto è rifiutato come sopra;
`Tabs::add` la mette dopo la scelta; poi la si sceglie come sopra, con un
albero di una finestra che mostra il buffer corrente, e gira
`after-select-tab-hook`; poi `after-make-tab-hook`, con la tab nuova già scelta
e `previous-tab` che nomina quella da cui è nata: un modulo può darle dei dati
senza nominarla.

Chiuderla, `close_tab`: l'ultima tab non si chiude, e la scelta non si chiude
con il prompt aperto. `before-close-tab-hook` gira con `closing-tab` che nomina
la tab che si chiude, che può non essere la scelta; se lo è, si sceglie la più
recente delle altre come sopra; poi `Windows::drop_tab` e `Tabs::remove`. Lo si
controlla di nuovo dopo l'hook, che può aver chiuso la tab, o tutte le altre. I
buffer restano tutti.

I tre hook fanno girare le funzioni aggiunte con nil, come `kill-editor-hook`:
`run_hook_of` senza un modo, perché una tab non è un genere di buffer.
`previous-tab` e `closing-tab` tengono un numero mentre l'hook gira, e dopo
tornano a ciò che tenevano, come `closed-buffer-name`.

I dati di una tab, `tab-put` e `tab-get`, sono per una tab ciò che `buffer-put`
e `buffer-get` sono per un buffer (@primitive-buffer): un valore Lisp qualunque
sotto una chiave, conservato e mai valutato, che se ne va con la tab. Due
primitive servono ai moduli che costruiscono sulle tab: `recent-buffer-names`
dà i nomi dei buffer nell'ordine della lista `recency` di `Buffers`, quelli mai
stati correnti in fondo, e `set-results-buffer` sceglie la lista che `M-g n`
percorre, o nessuna, sicché un modulo può tenerne una per tab (@risultati).

=== La barra <barra-tab>

La barra delle tab è dei front-end, come la barra dei menu (@menu): il nucleo
dice quali tab ci sono e che cosa dice ognuna, e ogni front-end la mette dove
vuole e la disegna come sa. `tab-bar-show` dice quando si vede: un numero N
con più di N tab, e quindi 1, il valore iniziale, solo con una seconda tab; t
sempre; nil mai. La barra non prende righe del frame: le finestre si
compongono nel frame meno le righe dell'area messaggi, con la barra o senza,
e il front-end che le dà una riga o un pannello sopra il frame chiede un
frame più basso, come fa per la barra dei menu.

La compone `snapshot` (@snapshot), in `tab_bar`, `None` quando non si vede. I
nomi e l'ordine vengono da `Tabs`, letti prima delle finestre come gli altri
campi piccoli, con `tab-bar-show` e `tab-bar-label-format`; la tab in vista e
il buffer di ogni tab da `Windows` (`tab`, `tab_buffers`), sotto il lock con
cui si compongono le finestre, così che la barra dica scelta sempre la tab di
cui si disegnano le finestre, anche a metà di un cambio. `expand_tab_label`
scrive l'etichetta di ogni tab: `%n` il nome, `%i` il posto da 1, `%b` il
buffer della finestra con il focus della tab (in vista, la prima affiancata
quando il focus è in un prompt o in una flottante), `%%`; un'altra sequenza
resta com'è scritta, come nella riga di stato, e un formato che non è una
stringa ricade sul formato iniziale `"%b"`. Lo spazio intorno a un'etichetta
è del front-end, che toglie quello che il formato scrive agli estremi.

#estratto("ui/tab_bar.rs")[
```rust
pub struct TabBar {
    pub tabs: Vec<TabLabel>,    // tutte, nell'ordine della barra
}

pub struct TabLabel {
    pub tab: TabId,
    pub name: String,
    pub text: String,           // tab-bar-label-format scritto per lei
    pub buffer: String,         // della sua finestra con il focus
    pub selected: bool,
}

pub enum TabBarAction { Select(TabId), Close(TabId), New }
```
]

Ciò che un front-end chiede dalla barra torna come `TabBarAction`:
`tab_bar_action` lo esegue come il comando del suo nome con il numero della
tab, `(tab-select N)`, `(tab-close N)` o `(tab-new)`, con gli hook dei comandi
e un gruppo di annullamento, come una voce di menu; una tab che non c'è più, o
il prompt del minibuffer aperto, non cambiano nulla, come per il comando
battuto. `TabBar::beside` dà la tab dopo o prima della scelta, facendo il
giro, per la rotella. `tab_bar_shown` dice se la barra si vede prima che si
chieda la fotografia: il front-end le dà la riga prima di sapere quanto è
alto il frame.

Le facce sono quelle di Emacs: `tab-bar` per la riga, `tab-bar-tab` per la
scelta, `tab-bar-tab-inactive` per le altre. `TabBarFaces::of` le sceglie dal
tema: una faccia senza stile, che nessun tema nomina, cede a quella della
riga di stato, `mode-line` per la scelta e `mode-line-inactive` per le altre
due (@facce). I front-end la chiedono al tema che arriva con la fotografia.

Nel terminale (@tui) la barra ha una riga sua, sotto quella della barra dei
menu e sopra il frame. `src/tui/tab_bar.rs` la dispone: ogni etichetta con
uno spazio per parte, la scelta in grassetto e con il suo `×`, che la chiude;
un `│` fra due etichette; dopo l'ultima `│ + `, che ne apre una, se la riga ha
almeno sedici celle. Quando le etichette non stanno, la riga ne mostra una
serie che contiene la scelta: dalla prima tab finché la scelta ci sta,
altrimenti dal punto più a sinistra che le lascia finire con la scelta; poi
quante ne stanno dopo. `<` e `>` stanno agli estremi della serie dove restano
fuori delle tab, e un'etichetta più larga dello spazio si taglia, mentre il
`×` resta. Il clic su un'etichetta la sceglie, sul `×` la chiude, sul `+` ne
apre una, su una freccia sceglie la tab accanto; il tasto centrale chiude la
tab sotto il puntatore; la rotella va lungo le tab, facendo il giro.

Nella finestra grafica (@gui) la barra è un pannello di egui sotto quello dei
menu (`src/gui/tabs.rs`): ogni tab è una linguetta con gli angoli in alto
arrotondati, nei colori delle facce, con l'etichetta e una croce che la
chiude, e la scelta è sottolineata; dopo l'ultima c'è un `+`. Con le facce
della riga di stato, che danno lo stesso fondo alla riga e alle tab non
scelte, la riga si scurisce un poco. Puntare una tab ne dice il nome e il
buffer. Quando le tab non stanno, la serie scorre e tiene in vista la scelta.
Il clic, il tasto centrale e la rotella fanno ciò che fanno nel terminale.

Sul filo la barra viaggia come il tema: intera in una fotografia intera, e in
una differenza solo quando è cambiata. `FrontEndState` dice al client se la
barra si vede, e `Request::TabBar` porta al server ciò che gli si è chiesto
(@remoto-protocollo); un client che non li conosce parla un altro
`SCREEN_PROTOCOL`, ed è rifiutato al saluto.

`tab_bar_tests` prova la barra nel nucleo: con una tab la fotografia non ne
ha, con due sì, e le finestre restano dove sono; t e nil; ciò che dice di ogni
tab; le etichette con `%n`, `%i` e `%b`; `beside`; le facce e il loro ripiego;
le azioni; la barra, le azioni e `FrontEndState` sul filo.
`tui_tab_bar_tests` prova la riga del terminale: la disposizione, lo
scorrimento con le frecce, la riga stretta, il mouse, la riga sotto la barra
dei menu. `gui/tests.rs` prova i clic sulle linguette, sulla croce e sul `+`,
e la rotella.

=== I comandi e gli agganci <agganci-tab>

I comandi sono in `features/tabs.lisp` (@mod-tabs), sopra le primitive:
`C-x t` come in Emacs, `C-<tab>` e `C-S-<tab>`. `tab-new`, `tab-close`,
`tab-rename` e `tab-move` sono già comandi in Rust, che il modulo lega e
basta. Vim (@mod-vim) ha `gt`, `gT`, `:tabnew`, `:tabclose`, `:tabnext` e
`:tabprevious`, scritti con le sole primitive.

Quattro hook (@hook) sono gli agganci per un modulo che lega buffer, shell,
compilazioni e comandi alle tab, come `project` (@tab-progetti). Sono globali
e si eseguono fino alla prima funzione che risponde: senza funzioni, o se
tutte rispondono `nil`, tutto va come senza tab. Una funzione risponde `nil`
per una tab che non ha nulla di suo, e la successiva viene chiesta: due
moduli non devono più salvare la funzione di prima e chiamarla.

#ref-table(
  columns: (4.6cm, 3.0cm, 1fr),
  header: ([Hook], [Modulo], [Che cosa decide]),
  [`listed-buffers-functions`], [`commands`], [Senza argomenti: i nomi dei buffer da offrire. `listed-buffer-names` prende la prima risposta, o tutti i buffer; `listed-other-buffer` è il più recente di quelli, non il corrente. La usano `C-x b` (con `C-u` tutti), `C-x C-b`, il menu Buffers, `capf-buffer-names` e `capf-buffer-words`.],
  [`eshell-open-functions`], [`eshell`], [Senza argomenti, da `M-x eshell` senza `C-u`: una risposta non `nil` è una shell che ha aperto la funzione, e `eshell` la rende senza aprire `*eshell*`.],
  [`compile-run-functions`], [`compile`], [Con il comando, da `compile` senza BUFFER, come da `C-c c`: la risposta è il nome dell'uscita dove la funzione l'ha eseguito.],
  [`shell-command-run-functions`], [`shell`], [Con il comando, da `shell-command` senza BUFFER, come da `M-!`: la risposta è il nome dell'uscita dove la funzione l'ha eseguito.],
)

Ogni modulo dichiara il suo hook con `define-hook`, dove lo esegue. Il prompt
di `C-x b` chiede l'elenco una volta, quando si apre, e lo filtra a ogni
tasto. `g` in un'uscita di compilazione riesegue nello stesso buffer, senza
chiedere a `compile-run-functions`.

`tab_commands_tests` prova i comandi e i tasti, `gt`, `gT` e `:tabnext`, e
gli agganci con una funzione e senza: i candidati di `C-x b` e di `C-u C-x b`,
la funzione chiesta una volta, l'elenco di `C-x C-b`, il menu, le due fonti
del completamento, `eshell`, `compile` e `shell-command`.

=== I costi

Chi non usa le tab non paga nulla: l'interprete non è toccato, gli agganci
valgono `nil` finché un modulo non li imposta, e con una tab sola la barra
non si compone. Il cambio di tab scambia un albero sotto il lock delle
finestre, e succede di rado. La storia di una finestra è una lista di al più
sedici nomi, aggiornata a ogni `show`; la chiusura di un buffer la scorre una
volta per finestra. Ciò che un modulo mette negli agganci si paga quando li
chiede: i buffer di una tab di progetto, per esempio, all'apertura di `C-x b`
(@tab-progetti).

=== Le decisioni <decisioni-tab>

+ *Tab normali nel nucleo, il loro senso nei moduli.* Il nucleo dà tab, dati e
  hook, e un modulo decide che cosa una tab voglia dire. Scartato: fare di ogni
  tab un'area di lavoro nel nucleo, con i suoi buffer e i suoi lavori, molto
  nucleo per una politica che ha senso solo con i progetti, e che toglieva le
  tab normali.
+ *Un compartimento per le tab, le finestre in `Windows`.* Nomi, ordine e dati
  non hanno bisogno del lock delle finestre, che `snapshot` tiene mentre
  compone, e non devono pesare su di esso; gli alberi invece stanno accanto a
  quello in vista, perché rinominare e chiudere un buffer ripuntano già le
  finestre sotto quel lock, e con gli alberi nascosti lo fanno in un passo
  solo. Scartati: tutto in `Windows`, che vi metterebbe valori Lisp; e
  disposizioni tenute dal Lisp, come in `tab-bar.el`, per cui non ci sono
  primitive e che resterebbero indietro a ogni rinomina o chiusura di un
  buffer.
+ *I dati della tab, non variabili della tab.* L'editor non ha variabili locali
  al buffer, e i moduli usano `buffer-put`; per le tab vale lo stesso.
  Scartato: variabili di contesto nell'interprete, che cambierebbero il
  linguaggio per ogni host, renderebbero ambiguo un `setq` nella
  configurazione e darebbero al Rust due modi di leggere una variabile, per
  uno stato che serve a un modulo solo.
+ *La storia per finestra.* Chiuso un buffer, una finestra torna a ciò che
  mostrava, come in Emacs; in una tab che un modulo dedica a un lavoro vuol
  dire un buffer di quel lavoro. Scartati: il buffer più recente dell'editor,
  lo stesso per tutte le finestre, che può venire da un'altra tab; e una
  correzione di un modulo dopo `after-close-hook`, che non raggiunge le
  finestre delle tab nascoste.
+ *Per tutti, senza opzione.* Con una finestra sola la storia dà quasi sempre
  il buffer più recente dell'editor; con più finestre ognuna torna al suo, ed è
  ciò che si aspetta chi viene da Emacs. Scartato: un'opzione per il
  comportamento di prima, una regola in più senza un caso che la chieda.
+ *L'ordine d'uso da una primitiva.* `recent-buffer-names` legge la lista dei
  recenti che `Buffers` tiene già. Scartato: tenerla in Lisp con gli hook, una
  copia dello stesso fatto che può sbagliare.
+ *Una lista di risultati per tab, nel modulo.* `set-results-buffer` lascia a
  un modulo salvare e rimettere la lista al cambio di tab. Scartato: una lista
  per tab nel nucleo, che le tab normali non vogliono.
+ *Con un prompt aperto la tab non cambia.* La risposta a un prompt si applica
  dove la domanda è stata fatta, e il prompt, una finestra affiancata in basso,
  andrebbe portato da un albero all'altro. Una tab nascosta si può chiudere
  anche allora: sullo schermo non cambia nulla.
+ *Le flottanti si chiudono al cambio.* Ognuna ricorda la finestra a cui
  restituire il focus, che è nell'albero che se ne va. Durano un momento --- un
  aiuto al punto, un backtrace --- e riaprirle costa poco.
+ *Gli id non tornano.* Come quelli delle finestre: un numero tenuto da un
  modulo non può finire a nominare una tab nata dopo.
+ *Ogni tab ha un nome.* Serve a scegliere una tab per nome, e a un modulo che
  dà alle sue tab il nome di ciò che contengono. La barra mostra il nome del
  buffer per impostazione iniziale. Il formato `%n` mostra il nome della tab.
+ *Hook per ogni modo, e la tab nuova anche scelta.* Gli hook delle tab sono
  globali, perché una tab non è un genere di buffer; una tab nuova fa girare
  `after-select-tab-hook` prima di `after-make-tab-hook`, così un modulo che al
  cambio mette da parte lo stato della tab lasciata lo fa anche quando nasce
  una tab. Scartato: gli hook del modo del buffer corrente, che darebbero a una
  tab il comportamento del buffer da cui la si apre.
+ *`tab-move` fa il giro.* Come in Emacs: spostare l'ultima tab a destra la
  porta in testa, e un passo non è mai rifiutato.
+ *Chiudere una tab non chiude i buffer.* Un buffer può avere modifiche, un
  processo, una copia di recupero; un modulo può chiederlo, se vuole.
  Scartato: chiuderli sempre, che perderebbe una shell al primo `tab-close`.
+ *La barra solo con più di una tab.* Con una tab sola non dice nulla e
  prende una riga a tutti; `tab-bar-show` la dà sempre o mai a chi la vuole
  così. È il default di Emacs. Scartato: la barra sempre, come in un
  browser, che cambia l'editor anche a chi le tab non le usa.
+ *La barra dei front-end, come quella dei menu.* Il nucleo dice quali tab ci
  sono, che cosa dice l'etichetta di ognuna, il suo buffer e quale è scelta;
  ogni front-end la mette e la disegna come sa: il terminale una riga di testo
  nelle facce, la finestra linguette vere, con la croce e il `+`. Il clic si
  risolve dove si è disegnato, e torna come `TabBarAction`, che nomina la tab
  con il suo numero e non con una colonna. Scartato: la barra composta dal
  nucleo come prima riga del frame, con colonne e facce già scelte, che era
  la scelta di prima: dava a ogni front-end l'aspetto di un terminale, e alla
  finestra niente linguette.
+ *Le facce cedono a quelle della riga di stato.* I temi che ci sono non
  nominano le facce nuove, e una barra senza colori non si distinguerebbe dal
  testo. Scartato: aggiungere le tre facce a ogni tema, che lascerebbe senza
  barra visibile ogni tema dell'utente.
+ *I comandi in un modulo.* Sono poche righe sopra `tab-list` e
  `tab-select`: in Lisp si leggono e si cambiano, e un utente li toglie con
  `default-configuration-skip`. Scartato: scriverli in Rust accanto alle
  primitive, che li avrebbe resi l'unico modo di avere le tab.
+ *Vim con le sole primitive.* `gt` deve andare anche senza il modulo `tabs`,
  che si può togliere. Scartato: chiamare `tab-next`, che legherebbe `vim` a
  un modulo che non chiede.
+ *`C-<tab>` legato anche se molti terminali non lo mandano.* La finestra
  grafica lo distingue da Tab; nei terminali che non lo fanno resta
  `C-x t o`. Scartato: un altro tasto, lontano da quello che chi viene da un
  browser o da Emacs si aspetta.
+ *Gli agganci sono variabili, non hook.* Uno solo decide, e la sua risposta
  conta: chi offre i buffer, chi apre la shell. Hanno la forma di
  `read-buffer-function` in Emacs: `nil` lascia il comportamento di prima, e
  per la shell e la compilazione anche una risposta `nil`. Scartati: hook con
  `add-hook`, che chiamano tutti e non rispondono; i buffer di una tab nel
  nucleo, che le tab normali non vogliono; tasti diversi per tab, che le
  keymap globali non danno; e un modo di rimappare i comandi nel nucleo, che
  non c'è e servirebbe solo qui.
+ *L'elenco una volta per prompt.* La funzione può costare --- leggere i dati
  della tab, un progetto --- e il filtro gira a ogni tasto. Scartato: chiederlo
  a ogni tasto, per vedere anche un buffer nato mentre si scrive.
+ *`C-u C-x b` dà tutti i buffer.* Con un elenco ristretto un buffer di fuori
  resta a un tasto, senza togliere la funzione. Scartato: un comando a parte.
+ *`g` riesegue dove ha eseguito.* `compilation-recompile` passa il buffer
  d'uscita, e `compile-run-functions` non è chiesto: la build resta nel buffer
  che si sta guardando.
+ *Le tab si salvano, le loro finestre no.* Nella sessione vanno il nome,
  l'ordine, la scelta e i dati leggibili di ogni tab (@memoria): una tab di
  progetto torna del suo progetto. L'editor non riapre i buffer a un nuovo
  avvio, e rifare le disposizioni vorrebbe dire riaprire i loro file: ogni
  tab riparte con una finestra sul buffer corrente. Scartato: riaprire i
  file, che sarebbe un `desktop` di Emacs, una funzione a sé.

== `snapshot`: dalla memoria alla fotografia <snapshot>

`snapshot(&env, larghezza, altezza)` costruisce il `FrameSnapshot`. Prende i
lock in un ordine fisso e non fa I/O; il disegno avviene dopo, senza lock.

+ Abbassa il segnale del lavoro di sfondo (`BackgroundChange::taken`): ciò che
  i lavori hanno cambiato fin qui è in questa fotografia.
+ Legge dalle variabili Lisp e dai campi piccoli tutto ciò che serve
  #emph[prima] di toccare finestre e buffer: `echo-message-timeout`, il tema,
  l'input in sospeso (`pending_input`), il messaggio della keymap transitoria,
  `mode-line-format`, `window-separator`, la configurazione del margine
  (`display-line-numbers-type`, `display-line-numbers-width`), se la
  colorazione è in corso; e la tabella
  sintattica della finestra con il focus, se il suo buffer ha
  `show-paren-mode` acceso, e il modello della ricerca o della sostituzione
  in corso, se `highlight-all-matches` lo chiede (@evidenziazioni).
+ Legge da `Tabs` i nomi delle tab nell'ordine della barra e, se la barra si
  vede, `tab-bar-label-format` (@barra-tab).
+ Copia fuori dal deposito le segnalazioni dei file che le finestre mostrano
  (`finding_marks`), un lock alla volta (@segnalazioni-schermo).
+ Copia da `menus` le etichette della barra, se `menu-bar-mode` è acceso,
  composta per i modi del buffer per cui è, e ne prende il menu che il
  front-end deve aprire (@menu).
+ Legge l'area messaggi, vuota se il messaggio è scaduto.
+ Con `windows` in scrittura (lo scorrimento può dover seguire il punto) e
  `buffers` in lettura, attraverso `windows_mut_with_buffers`, cerca la
  coppia di parentesi della finestra con il focus e, se l'area messaggi è
  vuota, vi mette il messaggio della segnalazione al punto della finestra
  con il focus. Poi taglia in righe ciò che l'area messaggi mostra --- il
  messaggio della keymap transitoria, se c'è, altrimenti il messaggio ---
  con `echo_rows` (`ui/echo_area.rs`), fino a quante ne concede
  `max-echo-area-height` (@area-messaggi); compone la barra delle tab, con
  la tab in vista e il buffer di ogni tab; compone ogni foglia dell'albero
  nel rettangolo del frame meno quelle righe, raccogliendo i separatori, e
  poi le flottanti.
+ Consuma il testo destinato agli appunti (`take_pending_clipboard`).

Ogni foglia si compone come dice @composizione. Le finestre flottanti si
compongono dopo, ognuna nel suo rettangolo, senza margine né riga di stato.

=== L'area messaggi <area-messaggi>

L'area messaggi ha una riga per ogni linea di ciò che dice. `echo_rows(testo,
limite, larghezza)` divide il testo a ogni `\n` (e a ogni `\r\n`); il `\n`
finale chiude l'ultima linea e non ne apre un'altra, e un testo vuoto è una
riga vuota. Una linea più larga del frame va a capo nelle righe sotto,
divisa fra due caratteri, così che uno largo non si spezzi (`wrap`). Con più
righe del limite si mostrano le prime, e l'ultima si accorcia quanto basta
per finire con quante ne mancano, `[+12 lines]`, sempre visibile.

Il limite è `echo_area_limit` (`editor/settings.rs`), letto da
`max-echo-area-height` prima di ogni lock: un numero sotto 1 è quella parte
dell'altezza del frame, uno da 1 in su quel numero di righe, come
`max-mini-window-height` di Emacs; ogni altro valore vale il default, 0,25.
Il risultato sta fra 1 e l'altezza del frame meno 1, perché le finestre
tengano una riga. Le righe dell'area messaggi le cedono le finestre affiancate
in basso, il minibuffer compreso, che resta subito sopra; le riprendono quando
il messaggio scade, lo sostituisce uno più corto o comincia il comando dopo
quello che l'ha scritto (@esecuzione). Le flottanti hanno le loro
coordinate e non si spostano: l'area messaggi, disegnata dopo, le copre dove
le incontra.

Il messaggio della segnalazione al punto è la prima linea del messaggio della
segnalazione (@segnalazioni-schermo), e quindi non allarga mai l'area.

#ref-table(
  columns: (4.4cm, 1fr),
  header: ([Campo di `FrameSnapshot`], [Contenuto]),
  [`views`], [Un `RenderableWindowView` per finestra: rettangolo, nome del buffer, titolo, focus, cursore relativo, righe di testo, evidenziazioni (riga, colonne, faccia), riga di stato, bordo, margine e sua larghezza, e la scala (`scale`): quante celle del frame è grande una cella del testo e del margine (@zoom). Rettangolo, larghezza del margine e riga di stato sono in celle del frame; righe, evidenziazioni, cursore e celle del margine in quelle della finestra, di cui `text_size` dice quante stanno nel rettangolo.],
  [`separators`], [Rettangoli e carattere delle linee tra finestre affiancate.],
  [`echo_message`, `prompt`], [Il messaggio, o quello della segnalazione al punto quando non ce n'è, e l'eventuale offerta della keymap transitoria, che lo sostituisce.],
  [`echo_area`], [Le righe dell'area messaggi, dall'alto, come il front-end le disegna in fondo al frame: le linee dell'offerta o del messaggio, al più `max-echo-area-height`; una riga vuota se non c'è nulla da dire. `echo_height()` ne conta almeno una, `echo_top()` dà la riga da cui partono.],
  [`pending_input`], [`C-u 4 C-x-`: ciò che l'editor sta leggendo.],
  [`theme`], [Gli stili delle facce (`Arc<Theme>`).],
  [`focused_window_id`, `width`, `height`], [Come dice il nome.],
  [`colouring_pending`], [La colorazione non ha finito: ridisegnare tra 40 ms.],
  [`clipboard`], [Testo che il front-end deve mettere negli appunti di sistema, se presente.],
  [`menu_bar`], [Le etichette dei menu della barra, mentre `menu-bar-mode` è acceso, un separatore tra due gruppi come `--`; vuoto altrimenti.],
  [`menu`], [Un `MenuRequest`: il menu che il front-end deve aprire, su un frame solo (@menu).],
  [`tab_bar`], [La barra delle tab, mentre `tab-bar-show` la mostra: ogni tab con il suo numero, il nome, l'etichetta, il buffer e se è la scelta; `None` altrimenti. Non prende righe del frame: dove metterla e come disegnarla è del front-end (@barra-tab).],
)

== La composizione di una finestra <composizione>

`compute_tiled_views` (`ui/compose.rs`) percorre l'albero delle finestre: una
divisione taglia il suo rettangolo con `split_rects` e registra la linea tra i
due figli, una foglia si compone in un `RenderableWindowView`. Le impostazioni
lette dal Lisp prima dei lock --- il formato della riga di stato e il margine
--- viaggiano insieme, in un `ComposeSettings`, con le evidenziazioni del
momento (@evidenziazioni). Per ogni foglia, in
quest'ordine:

+ registra sulla finestra il rettangolo intero, riga di stato compresa: è ciò
  contro cui si prova un clic;
+ toglie l'ultima riga per la riga di stato (@riga-di-stato), se la finestra ne
  ha almeno due; decide con `window_scale` quanto è grande una cella del suo
  testo, 1 se il front-end non disegna testo in scala (@zoom), e registra la
  scala, le righe del frame che restano (`text_frame_rows`) e quante righe
  delle sue celle vi stanno (`text_height`);
+ se il buffer è di un terminale, compone le righe della sua griglia al posto
  del testo, con `terminal_view`, nelle celle della finestra, e ha finito
  (@term-disegno);
+ legge il punto e il numero di righe del buffer sotto un'acquisizione sola del
  suo lock;
+ calcola il margine (@margine), con le colonne dei segni se il buffer ha
  segnalazioni (@segnalazioni-schermo), nelle celle della finestra, e lo toglie
  dal rettangolo, a sinistra, con tutte le colonne del frame in cui arriva
  (`frame_cells`); il resto del rettangolo, contato nelle celle della
  finestra, è la griglia del testo: da qui in poi scorrimento, cursore,
  evidenziazioni e celle del margine conoscono solo le colonne e le righe di
  quella griglia;
+ compone le righe visibili (@righe), segue il punto se si è mosso o se la
  finestra ha cambiato forma, e ricompone le righe se lo scorrimento verticale
  è cambiato; le righe servono prima dello scorrimento perché ciò che deve
  restare visibile è la colonna del cursore sullo schermo, che il testo
  virtuale può spostare;
+ raccoglie le evidenziazioni in colonne del buffer con `window_highlights`,
  nell'ordine #emph[sintassi → spazi a fine riga → segnalazioni →
  corrispondenze → overlay → regione → parentesi], e le porta sullo schermo
  con `place`; aggiunge per
  ultime le facce del testo virtuale, perché le ultime vincono;
+ dopo lo scorrimento, che decide quali righe si numerano, calcola le celle del
  margine.

Segue il punto la finestra con il focus, e ogni finestra affiancata mentre la
tastiera è in una flottante, come durante una ricerca incrementale; il cursore
lo disegna solo la finestra con il focus. I colori della sintassi vengono dalla
cache della colorazione (`syntax_highlights`), che la composizione legge e non
riempie mai. Gli overlay si chiedono alla loro tabella per le sole righe
visibili (`overlay_highlights`), e uno che porta uno stile scritto dentro lo
passa all'evidenziazione, come i colori di `term-copy`; la regione (`region_highlights`) è un
intervallo per riga, o le stesse colonne su ogni riga per un rettangolo. Un
buffer che non c'è più dà una finestra vuota, non un errore (`compose_layout`).
Le finestre flottanti ricevono le stesse evidenziazioni, nello stesso ordine,
con `window_highlights`, e poi il testo virtuale, così un buffer si vede uguale
in una finestra affiancata e in una flottante.

== Le evidenziazioni del momento <evidenziazioni>

Quattro cose si disegnano per un fotogramma solo, ricalcolate a ogni
`snapshot` e mai conservate nel buffer: la parentesi accanto al punto con
quella che le corrisponde, ogni corrispondenza di una ricerca o sostituzione,
gli spazi a fine riga e la riga del punto. Parentesi, spazi e riga sono di
`show-paren-mode`, `whitespace-mode` e `hl-line-mode` (@modi-minori), e si
disegnano dove il rispettivo modo è acceso. Le corrispondenze le spegne
`highlight-all-matches`, `t` in partenza.

#ref-table(
  columns: (3.0cm, 1fr, 1fr),
  header: ([], [Le parentesi], [Le corrispondenze]),
  [Dove], [La sola finestra con il focus, affiancata o flottante.], [Ogni finestra che mostra il buffer cercato.],
  [Che cosa si legge prima dei lock], [Il buffer della finestra con il focus, il suo modo e la tabella sintattica del modo (`paren_table`), se il buffer ha `show-paren-mode` acceso.], [Il `Pattern` della ricerca in corso, o quello della sostituzione con il suo intervallo, da `Runtime` (`search_marks`).],
  [Dove si calcola], [In `paren_spots`, dentro `windows_mut_with_buffers`, con il buffer letto lì, se è ancora in quel modo e ha ancora `show-paren-mode` acceso: `sexp::pairing`, o `sexp::pairing_under` dove il buffer ha la proprietà `show-paren-under-cursor`, dà un `Pair`, e due `SpotMarks` in posizioni del buffer.], [In `match_highlights`, durante la composizione di ogni foglia, dopo lo scorrimento: `Pattern::scan` sulle sole righe visibili.],
  [Faccia], [`show-paren-match`; `show-paren-mismatch` per due delimitatori di tipo diverso o per uno senza compagno.], [`lazy-highlight`, sotto gli overlay e la regione.],
  [Costo massimo], [`SHOW_PAREN_REACH` caratteri (102 400) per parte del punto.], [Le righe visibili, e al più `MATCHES_PER_WINDOW` (2000) corrispondenze per finestra.],
)

Gli spazi a fine riga li trova `trailing_highlights`, durante la
composizione di ogni foglia e di ogni flottante, sulle righe visibili: una
serie di spazi e Tab che chiude la riga, o la riga intera se è fatta solo di
quelli, nella faccia `trailing-whitespace`. Si disegnano solo nei buffer che
visitano un file e hanno `whitespace-mode` acceso (`WHITESPACE_MODE`, in
`ui/compose.rs`): lo dice il buffer che si sta componendo, sotto i lock del
fotogramma, e prima non si legge nulla. Nella finestra con il focus la riga
del punto non li disegna se il punto è tra loro o alla loro fine.

`hl_line_highlights` legge il modo e la riga logica del punto sotto il lock
del buffer, durante la composizione della finestra selezionata. Ignora i
prompt e lavora sul `Layout` già pronto: ogni `Row` con quel numero di riga
produce un `Highlight` nella faccia `hl-line`, da zero alla larghezza del
rettangolo del testo. Con il wrap ne produce uno per ogni continuazione
visibile; comprende lo spazio dopo il testo, ma non margine, bordo o riga di
stato. Foglie e flottanti lo aggiungono prima delle altre facce, senza creare
overlay né modificare testo o versione. La GUI fonde gli stili cella per
cella; la TUI ridisegna i tratti e conserva il fondo `hl-line` per una faccia
successiva senza fondo proprio e senza inversione. Un fondo esplicito o la
regione in video inverso prevalgono.

La riga si espande in coordinate di schermo perché il suo spazio vuoto non
ha colonne nel buffer: così non serve un valore sentinella per la fine riga,
e lo stesso percorso copre testo virtuale, scorrimento e wrap. Il costo è
limitato alle righe del `Layout` visibile, senza dipendere dalla lunghezza del
file.

`ComposeSettings` porta le prime due cose alla composizione, accanto al
formato della riga di stato e al margine: `matches`, una `SearchMarks` con il
buffer, il modello e i caratteri entro cui una corrispondenza conta (tutto il
buffer per una ricerca, `from..limit` per una sostituzione, cioè ciò che resta
da offrire), e `spots`, una `SpotMarks` con l'id della finestra e le
posizioni. `window_highlights` mette tutto insieme
nell'ordine di disegno --- colorazione, spazi a fine riga, segnalazioni
(@segnalazioni-schermo), corrispondenze, overlay, regione, parentesi --- per le foglie e per le flottanti allo stesso
modo, e riceve se la finestra ha il focus.

`pairing` (@scanner) guarda prima il carattere dopo il punto, se è
un'apertura, poi quello prima, se è una chiusura, come `show-paren-mode` in
Emacs. Ferma una scansione sul delimitatore e controlla che lo stia leggendo
come codice: la scansione deve fermarsi esattamente lì, nello stato `Code`, e
il passo seguente deve aprire una lista o chiuderla. Così una parentesi in
una stringa, in un commento o in un letterale di carattere non è un
delimitatore, e una che apre un commento (`(*`) nemmeno. Per un'apertura si
fanno passi finché la pila non torna alla profondità di prima: la chiusura è
l'ultimo carattere letto. Per una chiusura il compagno è il `delimiter` del
frame in cima alla pila, che è quello che la chiusura toglierà, come fa lo
scanner con ogni chiusura. Il tipo si confronta con i caratteri che
`SyntaxClass::Open` e `Close` portano.

Dove il buffer ha la proprietà `show-paren-under-cursor` non nulla
(`SHOW_PAREN_UNDER_CURSOR`, in `editor/frame.rs`, letta da `paren_spots` sotto
il lock del buffer che ha già), il cursore sta sul carattere dopo il punto,
come nello stato Normal di Vim: `paren_spots` chiede allora `pairing_under`, che
guarda quel carattere soltanto, apertura o chiusura, con le stesse due
funzioni. La proprietà la mette `vim` (@mod-vim) entrando in Normal e la toglie
negli altri stati.

La sessione di ricerca tiene il modello compilato (`Isearch::pattern`), che
`isearch-update` scrive a ogni tasto: `None` quando non c'è nulla di scritto,
o quando una regexp non è ancora valida, e allora non si disegna nulla. La
sostituzione ha già il suo `pattern`; una sostituzione finita (`done`) non
disegna più nulla.

Le decisioni:

+ *Sullo schermo, non nel buffer.* Un overlay per ogni corrispondenza
  andrebbe ricalcolato su tutto il buffer a ogni tasto, e tolto a ogni uscita
  dalla ricerca, anche quando la si lascia con un tasto qualunque; e un
  overlay per la parentesi a ogni movimento del punto. Calcolate durante la
  fotografia, non c'è nulla da togliere, e ciò che si vede è sempre lo stato
  di quel momento. Scartato: gli overlay di Emacs (`isearch-lazy-highlight`
  con un timer), che servono a un ridisegno incrementale che qui non c'è.
+ *Le corrispondenze solo nelle righe visibili.* Il costo dipende dalla
  finestra, non dal file, e non c'è un contatore da tenere aggiornato. Il
  prezzo è che una corrispondenza che comincia sopra la prima riga, o finisce
  sotto l'ultima, non si disegna; il manpage `searching` lo dice nei limiti.
  Le righe visibili si cercano intere e in un pezzo solo, così `^`, `$` e
  `\b` vedono gli stessi bordi di riga che vede la ricerca.
+ *La parentesi sotto i lock del fotogramma.* La coppia si cerca con il
  buffer letto dentro `windows_mut_with_buffers`, lo stesso che si compone,
  così la fotografia resta uno stato in cui l'editor è stato. La tabella
  sintattica non si può leggere lì, perché `modes` non ha posto nell'ordine
  dei lock (@ordine-lock): si legge prima, con il modo, e se nel frattempo il
  buffer ha cambiato modo, o ha spento `show-paren-mode`, la coppia non si
  disegna per quel fotogramma.
+ *Un tetto alla scansione.* Il calcolo si ripete a ogni fotogramma: senza un
  limite, una parentesi aperta in cima a un file grande costerebbe il file
  intero a ogni tasto. Il limite vale anche all'indietro, dalla fotografia
  dello scanner più vicina (`scan_resume`): appena dopo una modifica, prima
  che il `Prescanner` la raggiunga, una parentesi lontana dall'ultima
  fotografia valida non si disegna. È la stessa distanza di
  `blink-matching-paren-distance` in Emacs.
+ *Solo la finestra con il focus, per le parentesi.* Le altre finestre non
  disegnano il cursore, e una coppia accesa in ognuna, senza il cursore che
  dice perché, distrarrebbe da quella in cui si scrive. Le corrispondenze si disegnano
  invece in tutte: si cerca guardando, anche nell'altra metà dello schermo.
+ *Gli spazi a fine riga solo nei file.* Un elenco, l'aiuto, l'uscita di un
  comando o il `*scratch*` non si salvano, e spazi in fondo a una riga lì non
  sono un errore di nessuno: disegnarli sarebbe rumore. `whitespace-mode`
  può essere acceso anche lì, e non disegna nulla. Scartato: un elenco di
  modi esclusi, che ogni modulo nuovo dovrebbe allungare.
+ *Non dove si sta scrivendo.* Uno spazio appena scritto prima della parola
  successiva è uno spazio a fine riga per un istante: colorarlo farebbe
  lampeggiare il rosso a ogni parola, come Emacs evita allo stesso modo. Lo
  si salta solo nella finestra con il focus, la sola che disegna il cursore.
+ *Nulla senza i moduli.* `show-paren` e `whitespace`
  (@mod-show-paren, @mod-whitespace) accendono i loro modi in ogni buffer;
  `hl-line` (@mod-hl-line) lo lascia spento finché non è scelto: un editor senza moduli resta neutro, e quello che arriva con
  `default-configuration` mostra le coppie e ciò che un file non dovrebbe
  avere.
+ *Una regexp vuota non si disegna.* Una corrispondenza vuota, come quella di
  `x*` tra due caratteri, non ha un carattere su cui stare.
+ *Il carattere sotto il cursore, dove il cursore ci sta sopra.* In Normal il
  cursore copre il carattere dopo il punto: la chiusura prima del punto gli
  sta accanto, e accenderla direbbe che appartiene a ciò su cui il cursore non
  è. Si accoppia solo il carattere sotto, come fa il `matchparen` di Vim in
  Normal. Chi lo chiede è il buffer, con una proprietà, e non `vim-mode`: il
  nucleo non sa nulla di Vim, e un altro modulo modale può chiedere lo stesso.
  Scartato: spostare il punto avanti di uno per la durata della ricerca quando
  sotto c'è una chiusura, che altrove accenderebbe ancora la chiusura accanto
  al cursore.

== Le segnalazioni sullo schermo <segnalazioni-schermo>

Le segnalazioni del deposito (@segnalazioni) si disegnano come le
evidenziazioni del momento: ricalcolate a ogni `snapshot`, mai conservate nel
buffer. Dove un buffer che visita un file ha `findings-mode` acceso
(`FINDINGS_MODE`, in `editor/findings.rs`), ogni segnalazione sul suo file ha
quattro forme: il suo intervallo nella faccia della sua gravità, un segno nel
margine sulla riga dove comincia, un posto nel conteggio della riga di stato,
e il suo messaggio nell'area messaggi quando il punto ci sta sopra e l'area
non ha altro da dire. Il modo è del modulo `findings` (@mod-findings), che fa
anche la lista che `M-g n` percorre; il disegno è in `ui/findings.rs`.

Il deposito non si tiene mai con un altro lock, e la fotografia deve essere
uno stato in cui l'editor è stato: le due cose si conciliano dividendo il
lavoro in due tempi. Prima dei lock del fotogramma, `finding_marks` legge i
buffer che le finestre mostrano, da `windows`; per ognuno, da solo, se ha il
modo acceso e quale file visita; poi, dal deposito, da solo, i `Set` di quei
file. Ne fa un `FindingMarks`: per buffer, un `FindingMark` per segnalazione,
con gli id dei suoi marcatori, il posto del produttore, il rango della
gravità, le due facce, il segno e il messaggio già scritto, e il testo di
`%!`. Sotto i lock del fotogramma resta da leggere solo dove i marcatori sono
ora, nel buffer che si compone: ciò che si vede è il testo di quel momento,
modifiche comprese.

#canvas(height: 5.0cm)[
  #node(2.2cm, 0.8cm, 3.6cm, 0.9cm, [`windows`: \ i buffer mostrati])
  #node(6.8cm, 0.8cm, 4.0cm, 0.9cm, [ogni buffer, da solo: \ il modo, il file])
  #node(11.6cm, 0.8cm, 4.0cm, 0.9cm, [`findings`, da solo: \ `for_file`])
  #node(15.8cm, 0.8cm, 3.0cm, 0.9cm, [`FindingMarks`], fill: paper)
  #carrow((4.0cm, 0.8cm), (4.8cm, 0.8cm))
  #carrow((8.8cm, 0.8cm), (9.6cm, 0.8cm))
  #carrow((13.6cm, 0.8cm), (14.3cm, 0.8cm))
  #node(15.8cm, 2.8cm, 3.0cm, 0.9cm, [i marcatori, \ in offset], fill: accent.lighten(85%))
  #carrow((15.8cm, 1.25cm), (15.8cm, 2.35cm))
  #segment((14.3cm, 2.8cm), (3.0cm, 2.8cm))
  #carrow((3.0cm, 2.8cm), (3.0cm, 3.95cm))
  #carrow((7.4cm, 2.8cm), (7.4cm, 3.95cm))
  #carrow((11.4cm, 2.8cm), (11.4cm, 3.95cm))
  #carrow((15.8cm, 3.25cm), (15.8cm, 3.95cm))
  #node(3.0cm, 4.4cm, 3.6cm, 0.9cm, [`finding_highlights`: \ gli intervalli])
  #node(7.4cm, 4.4cm, 3.6cm, 0.9cm, [`line_signs`: \ i segni nel margine])
  #node(11.4cm, 4.4cm, 3.6cm, 0.9cm, [`%!` nella \ riga di stato])
  #node(15.8cm, 4.4cm, 3.4cm, 0.9cm, [`finding_message_at`: \ l'area messaggi])
  #note(0.2cm, 1.75cm)[prima dei lock del fotogramma, un lock alla volta]
  #note(3.3cm, 3.35cm)[sotto i lock del fotogramma]
]

#ref-table(
  columns: (3.0cm, 1fr),
  header: ([Forma], [Come]),
  [Intervallo], [`finding_highlights`, in `window_highlights` dopo gli spazi a fine riga e prima delle corrispondenze, per foglie e flottanti: `span_highlights` sulle righe visibili, nella faccia `finding-error`, `finding-warning`, `finding-info` o `finding-hint`. Le segnalazioni sono in ordine di gravità crescente, così la più grave, disegnata per ultima, vince su quelle che copre. Una senza intervallo prende una cella, quella dopo la riga se cade alla sua fine.],
  [Segno], [`line_signs` dà a ogni linea visibile su cui comincia una segnalazione il segno della più grave, `E`, `W`, `I` o `H`, nella faccia `finding-…-sign`; `sign_cells` lo mette nelle colonne dei segni (@margine). Le colonne ci sono finché il buffer ha segnalazioni, non nelle flottanti e non nel minibuffer.],
  [Conteggio], [`%!` (@riga-di-stato): le gravità che ci sono, ciascuna con la sua lettera e dopo uno spazio, ` E2 W1`, contate in `finding_marks`; nulla senza segnalazioni.],
  [Messaggio], [`finding_message_at`, per il buffer della finestra affiancata con il focus: fra le segnalazioni su cui sta il punto, dal loro inizio al carattere prima della fine, la più grave, la prima data se più d'una lo sono, e quante altre ci sono. `snapshot` la mette nell'area messaggi solo se questa è vuota.],
)

Il posto di una segnalazione è quello dei suoi marcatori quando il buffer li
ha entrambi, e quello del produttore altrimenti, letto nella sua unità, che il
`FindingMark` porta, e tenuto dentro il testo come fanno le domande al
deposito. Fra la copia e i lock può arrivare una
sostituzione, che toglie i marcatori vecchi: per un fotogramma l'insieme di
prima si disegna al posto che il produttore aveva detto, e il successivo
disegna il nuovo.

La lista è del modulo: `findings-list` e `findings-list-under` chiedono le
segnalazioni con `findings-for-file` e `findings-under`, ne fanno un buffer
`*Findings*` e lo attaccano come lista di risultati con `results-put`
(@risultati), con `findings--draw` come `results-refresh`, che le chiede di
nuovo prima di ogni passo di `M-g n`.

Le decisioni:

+ *Come le evidenziazioni del momento, non come overlay.* Un overlay per
  segnalazione andrebbe rifatto a ogni sostituzione e tolto a ogni
  `finding-clear`, e due copie del posto, l'overlay e il marcatore, si
  dovrebbero tenere d'accordo. Calcolate nella fotografia, non c'è nulla da
  togliere, e un produttore che sostituisce le sue segnalazioni cambia lo
  schermo senza un passo in più. Scartato: gli overlay di Flymake in Emacs,
  che servono a un ridisegno incrementale che qui non c'è.
+ *Copiate prima, posizionate sotto i lock.* Il deposito è una foglia
  dell'ordine dei lock (@ordine-lock), e metterlo dentro
  `windows_mut_with_buffers` gli darebbe un posto nell'ordine. Le facce, i
  segni e i messaggi non dipendono dal testo e si preparano prima; solo i
  marcatori, che le modifiche spostano, si leggono con il buffer che si
  compone. Il costo è una copia, a ogni fotogramma, delle segnalazioni dei
  file mostrati, che si paga anche quando non si vedono tutte.
+ *Le colonne dei segni solo finché ci sono segnalazioni.* Due colonne
  sempre, in ogni file, si pagherebbero anche dove nessun produttore ha mai
  parlato; il prezzo di toglierle è che il testo si sposta di due colonne
  quando arriva la prima segnalazione e quando se ne va l'ultima, come con
  `signcolumn=auto` di vim. Scartato: la frangia di Emacs, che in un
  terminale non c'è.
+ *Una lettera per segno.* Una cella larga uno, che ogni terminale disegna e
  che si legge anche senza colori, come nel tema `monochrome`.
+ *Il messaggio al punto non scrive nell'area messaggi.* Scritto con
  `message` andrebbe tolto quando il punto se ne va, e coprirebbe un messaggio
  dell'editor; detto dalla fotografia quando l'area è vuota, sparisce da sé e
  cede il posto a ogni altro messaggio. Scartato: un `post-command-hook` in
  Lisp, che farebbe lo stesso lavoro dopo ogni comando, anche dove non si
  vede.
+ *La lista si chiede di nuovo prima di ogni passo.* Una lista fatta una volta
  direbbe ciò che i produttori dicevano allora; rifatta prima di ogni passo,
  come quella di una compilazione, segue il deposito. Il passo si conta per
  numero, come in ogni lista che si rifà (@risultati): se cambiano le
  segnalazioni prima di quella corrente, il passo può saltarne una.
+ *Nulla senza il modulo.* `findings-mode` si accende con il modulo, in ogni
  buffer; un editor senza moduli conserva le segnalazioni e non le disegna,
  come per le parentesi e gli spazi (@evidenziazioni).

== Le righe e le loro colonne <righe>

`Layout::compose` (`ui/layout.rs`) compone le righe di una finestra: una `Row`
per riga dello schermo, con la linea del buffer che mostra, il testo che si
disegna, e per ogni colonna della linea la cella in cui comincia e quante ne
prende. Senza `visual-line-mode` una riga mostra una linea intera, e lo
scorrimento orizzontale la taglia (`visible_text`), per celle. Il testo
virtuale si chiede alla sua tabella una volta per riga, non per carattere.

Una colonna del buffer è un carattere; una #emph[cella] è un posto dello
schermo. `ui/width.rs` dice quante celle prende un carattere, con la crate
`unicode-width`: due per un ideogramma o un'emoji, nessuna per un accento che
si combina con la lettera prima, una per il resto, i caratteri di controllo
compresi, che il renderer disegna come figure. Un tab si espande nella
composizione, in spazi fino al prossimo multiplo di `tab-width`, contando le
celle dall'inizio della riga, testo virtuale compreso: la larghezza è la
proprietà `tab-width` del modo del buffer, o la variabile, o 4, tra 1 e 64.
`snapshot` le legge dall'ambiente prima di prendere i lock dell'editor, una
per modo registrato (`TabWidths`); il mouse legge quella del modo del buffer
cliccato. La stessa misura serve ai due front-end: `width::cut` e `width::fit`
tagliano e riempiono per celle le righe, la riga di stato, il margine e i
titoli, e un carattere largo tagliato da un bordo diventa uno spazio per ogni
sua cella dentro, così ciò che segue resta dove è stato contato. Al Lisp la
stessa misura arriva con `string-width` e `string-pad` (`primitives/movement.rs`):
ciò che un modulo allinea in colonne, come le celle di `tables`
(@mod-tables), si allinea anche sullo schermo.

La mappa fa la corrispondenza tra colonne e celle. `to_screen` dice in quale
cella comincia una colonna del buffer, `to_buffer` il contrario: ogni cella di
un tab o di un carattere largo risponde con la sua colonna. Il testo virtuale
ancorato a una colonna si disegna prima di lei, così il punto non cade mai
dentro il testo virtuale; una cella dentro il testo virtuale risponde con la
colonna dell'ancora, e un clic su un suggerimento mette il punto sul carattere
davanti a cui sta. Oltre la fine della linea le due funzioni vanno una colonna
per cella, senza fermarsi: una selezione che continua sulla linea dopo mostra
selezionato l'a capo. Lo scorrimento orizzontale segue il punto in modo che
tutte le celle del suo carattere si vedano.

`place` è il solo punto in cui un'evidenziazione in colonne del buffer
(`BufferHighlight`) diventa una in colonne dello schermo (`Highlight`): la
mappa attraverso la riga, la sposta dello scorrimento orizzontale e la taglia
alla larghezza. Sintassi, overlay e regione passano tutti di lì, e coprono le
celle di ciò che coprono: tutte quelle di un tab o di un carattere largo. I
caratteri di controllo arrivano così come sono fino al renderer, che li
disegna come figure larghe una cella (␛, ␇…) invece di mandarli al terminale;
la GUI li salta. Un tab che arriva al renderer fuori dal testo, in un
messaggio o nel nome di un buffer, è `␉`.

=== Le righe visive <righe-visive>

`features/visual-line.lisp` definisce `visual-line-mode` con il sistema dei
modi minori (@modi-minori): stato nel buffer, etichetta `Wrap`, comando che
alterna lo stato o legge un argomento esplicito. Il modulo predefinito lo
carica senza accenderlo. Non ha una keymap propria: i tasti ordinari delle
righe (frecce, `C-p`/`C-n`, Home/End, `C-a`/`C-e`) eseguono i comandi
`move-*`, che scelgono il movimento visivo dove il modo è acceso.
Non ci sono una variabile globale e un secondo flag da tenere d'accordo.

`Row::wrap` divide la linea già composta in intervalli di celle: preferisce
gli spazi e spezza una parola più larga della finestra al confine di un
carattere. Le tabulazioni sono già espanse e i caratteri larghi già misurati;
gli accenti che non prendono celle restano con il carattere precedente. Il
testo del buffer resta identico, come la cronologia di undo e il flag delle
modifiche. Le righe di continuazione condividono la mappa delle colonne
attraverso un `Arc`, senza copiarla una volta per continuazione. Una fine
linea che cade esattamente sul bordo ha una riga visiva vuota per il punto.

Ogni `Row` conserva il numero della linea del buffer, l'indice della sua
continuazione e gli estremi del proprio intervallo di celle nella linea
composta. `row_of_position` sceglie la continuazione che contiene una
posizione; `to_screen` e `to_buffer` la traducono dentro quella riga. `place`
distribuisce ogni evidenziazione su tutte le continuazioni della sua linea,
tagliandola ai loro estremi. Anche le facce del testo virtuale si dividono
agli stessi confini.

`ui/visual_lines.rs` dà a una riga l'indirizzo `VisualPoint { line, row }` e
permette di avanzare, arretrare e comporre una finestra da quell'indirizzo.
Compone le linee visibili o attraversate da un movimento, senza scandire
l'intero buffer a ogni frame. Una cache locale conserva al massimo l'ultima
linea composta durante l'operazione.

`Window::scroll_y` resta una linea del file. `Window::wrap` aggiunge la
continuazione in cima e il layout appena disegnato, con larghezza,
tabulazione e versione del testo. Due finestre sullo stesso buffer hanno
quindi larghezze e posizioni indipendenti. La composizione toglie prima il
margine, azzera lo scorrimento orizzontale e segue il punto in righe visive;
il margine numera soltanto la prima continuazione. Il mouse legge le righe
registrate sulla finestra per risalire alla linea e alla colonna originali.

`primitives/visual_lines.rs` registra i quattro comandi visivi e i quattro
dei tasti ordinari, `move-next-line`, `move-previous-line`,
`move-beginning-of-line` e `move-end-of-line`, legati nella keymap globale
(le frecce in `fill_default_keymaps`, gli altri in `common-keymaps`). Ognuno
chiede al buffer corrente se `visual-line-mode` è acceso e si comporta come
il comando visivo o come quello logico; `next-line` e gli altri comandi
logici restano logici anche quando un tasto li esegue. Una serie di
`move-next-line`/`move-previous-line` conserva la colonna obiettivo, contata
come la conta il movimento che hanno fatto: dello schermo dove il buffer va a
capo, del buffer altrove. I movimenti verticali conservano la colonna dello schermo tra comandi
consecutivi e attraversano le continuazioni composte soltanto da testo
virtuale o da una parte di tabulazione, che non contengono posizioni proprie
del buffer. I comandi di movimento logico restano disponibili al Lisp.
`editor/visual_lines.rs` coordina lo scroll di pagina, la rotella e
`recenter`, componendo e registrando il nuovo layout anche tra due frame.

+ *Il movimento visivo nei comandi dei tasti, non nella keymap del modo.* Una
  keymap del modo minore starebbe sopra quella del modo maggiore e
  toglierebbe a un prompt la cronologia e a una lista di candidati la
  selezione; per questo `visual-line--turn-on` escludeva `completion-mode`.
  Nella keymap globale i comandi `move-*` cedono a ogni modo che lega gli
  stessi tasti, e l'esclusione l'hanno presa i ruoli (@ruoli).
+ *Comandi nuovi invece di `next-line` che guarda il modo.* Il codice Lisp
  che lavora sulle righe di un file, Vim compreso, chiama `next-line` e si
  aspetta righe logiche qualunque cosa mostri la finestra.

`tests/visual_line_tests.rs` verifica stato per buffer, testo e undo,
coordinate in entrambe le direzioni, tasti, scroll, ridimensionamento,
finestre divise, margine, selezioni, overlay, Unicode e testo virtuale.

== Il margine dei numeri <margine>

`display-line-numbers-mode`, un modo minore (@modi-minori), accende il margine
a sinistra del testo nelle finestre affiancate che mostrano il buffer: la
composizione lo chiede al buffer (`gutter::MODE`) con lo stesso lock con cui
ne legge il punto e il numero di righe. `display-line-numbers-type` dice quali
numeri (`LineNumbers`): quelli delle righe, contati da uno, o con `relative`
la distanza dalla riga del punto, che mostra il proprio numero. `gutter_columns` (`ui/gutter.rs`) dice
quante colonne prende: le cifre del numero più grande, almeno
`display-line-numbers-width` (3 per default, al massimo 20), più lo spazio
prima del testo; zero se al testo resterebbero meno di
`MIN_TEXT_WIDTH_FOR_GUTTER` (8) colonne. `gutter_cells` ne dà una cella per
riga dello schermo, larga esattamente quanto il margine, vuota oltre la fine
del buffer, con la faccia `line-number`, o `line-number-current` sulla riga del
punto. Un numero troppo largo per il margine perde le cifre di sinistra. Il
tipo e la larghezza si leggono in un `GutterSpec` prima che la composizione
prenda un lock; se il margine c'è lo decide ogni finestra, dal suo buffer.

Davanti ai numeri, o da sole se i numeri sono spenti, stanno le
`SIGN_COLUMNS` (2) colonne dei segni delle segnalazioni, finché il buffer ne
ha e se al testo restano almeno `MIN_TEXT_WIDTH_FOR_GUTTER` colonne
(@segnalazioni-schermo). `sign_cells` le mette in testa a ogni cella: il segno
e uno spazio sulla riga della prima continuazione di una linea, due spazi
altrove; `GutterCell::sign` dice la faccia del primo carattere, che i
front-end ridisegnano sopra la cella.

== La riga di stato <riga-di-stato>

La riga di stato prende l'ultima riga del rettangolo di una finestra affiancata
alta almeno due righe: una finestra di una riga la tiene per il testo, e le
strisce e le flottanti non ne hanno. Sta fuori dal rettangolo del testo come il
margine, ed è larga quanto la finestra, margine compreso.

`expand_mode_line` (`ui/mode_line.rs`) la scrive seguendo `mode-line-format`
(predefinito
`" %*%i %b   %m%n %s%!  L%l C%c   %p "`): `%b` nome del buffer, `%i` lo stato
dell'I/O del file, `%f` file (o
nome), `%m` modo, `%n` le etichette dei modi minori accesi, ognuna dopo uno
spazio (@modi-minori), `%d` la directory del buffer (@directory-di-lavoro), `%s` lo stato che il modo tiene nel buffer (`mode-line-state`, come
il `NORMAL` di vim), `%l` riga (da 1), `%c` colonna (da 0), `%p` posizione
(`All`, `Top`, `Bot` o percentuale), `%!` il conteggio delle segnalazioni,
che la composizione le passa già scritto (@segnalazioni-schermo), `%*` `**` se
modificato e `--` altrimenti, `%%`. `%p` dice `All` quando tutto il buffer sta nella finestra,
le cui righe di testo `expand_mode_line` riceve, come in Emacs; altrimenti
dice dove è il punto. Una sequenza `%` che non conosce
resta com'è scritta, e un formato che non è una stringa ricade su quello
predefinito.

`%d` non sta nel formato predefinito: chi la vuole la mette in
`mode-line-format`. Poiché `ui/` non nomina `editor/`, la composizione riceve
in `ComposeSettings` un `ModeLineDirectory` già pronto --- la directory
dell'editor, la home e lo stile letto da `mode-line-directory-style` --- e
`ModeLineDirectory::of` decide come `directory_of`: quella propria del
buffer, la cartella del file, quella dell'editor. Lo stile `abbreviated`,
predefinito, scrive la home come `~`; `full` il percorso com'è; un numero N
le ultime N directory dopo `…/`, contate dopo la `~`.

== Il renderer della TUI <tui>

`render_frame` (`src/tui/render.rs`) disegna una fotografia sullo standard
output attraverso `render_screen`, che scrive in qualunque `Write`: pulisce lo
schermo (`clear`), disegna il frame sotto le righe che `Bars` dà alle barre
(`draw_frame`, con le coordinate del frame tagliate da un `Clip`), poi la
barra delle tab sulla sua riga, se ne ha una (`draw_tab_bar`, @barra-tab), la
barra dei menu sulla riga 0, se ha la riga o se un suo menu è aperto, e i
menu aperti sopra tutto,
e infine (`finish`) il cursore, nascosto mentre un menu è aperto, e gli
appunti. `render_to`, per i test, è lo stesso senza barra né menu. Il frame si
disegna in quest'ordine: nasconde il cursore, mette in vigore i colori della pagina e
pulisce lo schermo; disegna i separatori (prima delle finestre, perché una flottante
deve poterli coprire); per ogni vista disegna bordo e titolo, ogni riga del
rettangolo riempita fino alla larghezza, contata in celle (così una flottante è opaca), il
margine cella per cella, le evidenziazioni sopra il testo, la riga di stato
sotto il rettangolo; poi l'area messaggi nelle sue righe in fondo
(`echo_area`, da `echo_top()`), l'input in sospeso allineato a destra
nell'ultima, il cursore #emph[per ultimo] e infine,
se c'è, la sequenza OSC 52 per gli appunti.

La pagina è la faccia `default`: i suoi colori, senza gli attributi (`page`).
`reset` chiude ogni tratto disegnato in una faccia con SGR 0 e rimette quei
due colori, così ciò che segue --- le righe di testo, i bordi, l'area
messaggi --- li ha senza chiederli, e `apply_style` scrive solo ciò che una
faccia cambia. Lo schermo si pulisce con i colori già in vigore, perché un
terminale cancella nel colore di sfondo corrente; dove la pagina ha uno
sfondo, le righe dell'area messaggi si scrivono intere, le sole che nessuna
finestra copre.
Con una faccia `default` senza colori non si emette nulla in più.

I colori sono risolti dal front-end secondo la profondità del terminale:
24 bit con `COLORTERM` che contiene `truecolor` o `24bit`; il cubo a 256 colori
(o la scala di grigi, se più vicina) con `TERM` che contiene `256color`;
altrimenti la voce più vicina dei 16 colori della tavolozza, nell'ordine di
`NAMED_COLORS`. Un indice passa com'è a 256 colori e a 24 bit, così il
terminale lo mostra con la sua tavolozza; a 16 colori passano com'è i primi
sedici, e degli altri si prende la voce più vicina all'RGB di xterm. Oltre a
grassetto, corsivo, sottolineato e inverso, `apply_style` scrive attenuato,
barrato, lampeggiante e invisibile, la sottolineatura nel suo stile (da `4:2`
a `4:5`) e nel suo colore (SGR 58). `finish` dà al cursore la forma che la
vista a fuoco chiede (DECSCUSR); senza una richiesta, quella che l'utente ha
dato al terminale, che `restore_terminal` rimette all'uscita.

Gli appunti in uscita passano da OSC 52 perché l'editor non sa di avere un
terminale e un programma esterno (`xclip`, `pbcopy`) non funzionerebbe via SSH.
In entrata non c'è nulla da leggere: il terminale consegna gli appunti con
l'incolla «bracketed», che diventa `insert-pasted-text`.

== La finestra grafica <gui>

`gui_main` (`src/gui/mod.rs`) apre una finestra con eframe, la libreria di
applicazioni di egui, quando lo standard input non è un terminale o quando la
riga di comando chiede `--gui`; `--font` le dà un file di caratteri a larghezza
fissa, e `--fallback-font`, che si può ripetere, i font di riserva. Come `tui_main`, disegna un `Backend` (@remoto-schermo): `Local`,
l'editor del processo, o `Remote`, una sessione. Ciò che la finestra vi
aggiunge è `Core`, un trait realizzato per ogni `Backend`: i tasti, il testo
scritto e i comandi delle scorciatoie della piattaforma, che passano da dove
passa il terminale, i tasti per `handle_key_event`. Così vim, le macro e gli
hook vedono ciò che si fa nella finestra come ciò che si fa nel terminale.

A ogni aggiornamento (`EditorApp::update`, in `src/gui/app.rs`) la finestra
legge gli eventi una volta per frame, chiama `tick`, disegna la barra dei
comandi, adatta la griglia alla finestra e chiama `resize` se è cambiata,
compone la fotografia con `snapshot` e la disegna (`src/gui/paint.rs`); poi
chiede il prossimo aggiornamento solo quando `next_redraw_in` o
`drag_scroll_in` danno una durata. Il lavoro di sfondo la sveglia come
sveglia il ciclo della TUI: la callback registrata con `on_background_change`,
il `waker` di `WindowFront` che `FrontEnd::start` consegna (@front-end),
chiama `request_repaint` sul contesto di egui. Ferma, la finestra non si
aggiorna: prima lo faceva ogni 250 ms anche quando nulla cambiava.
Chiudere la finestra chiama `close`: `Local` chiede all'editor di uscire come
`C-x C-c`, con le domande sui buffer modificati, e la finestra resta per
loro; `Remote` lascia la sessione, che continua, e la finestra si chiude.

Sopra la griglia, mentre `menu-bar-mode` è acceso, c'è la barra dei menu di
egui (`egui::MenuBar`), con le etichette dell'ultima fotografia, un separatore
come la riga verticale di egui, e, in fondo a destra, i pulsanti − e + della
dimensione del testo di tutta la finestra. Ctrl con la rotella, invece, va al
core come una rotella con Ctrl, e ingrandisce o rimpicciolisce il testo del
buffer sotto il puntatore (@zoom); Cmd su macOS vale Ctrl. Anche Ctrl con
`+`, `=`, `-` e `0`, che egui prende alla fine del frame per ingrandire tutta
la finestra, sono dell'editor: `set_up_context` spegne `zoom_with_keyboard`,
perché `C-x C-+` e i tasti dopo scalino solo il buffer. La barra si risolve con `menu_bar` quando uno dei
suoi menu si apre, si tiene finché uno resta aperto, ed è disattivata mentre
un prompt è aperto. Un clic destro nella griglia passa al core come
`Down(Right)` al rilascio del tasto, nella cella in cui era stato premuto; il
menu che la fotografia chiede si apre come `egui::Popup` di genere menu,
accanto alla cella del clic o sotto l'etichetta della barra, e finché è aperto
i tasti e i clic non arrivano al buffer (`src/gui/menus.rs`, @menu).
Sotto la barra dei menu, mentre l'ultima fotografia ne ha una, c'è il
pannello della barra delle tab, e ciò che vi si chiede va al core con
`tab_bar_action` prima che si componga la fotografia dopo (@barra-tab). I due
pannelli si mostrano prima che si chieda la fotografia: quando una barra
cambia, la finestra chiede subito l'aggiornamento che la mostra.

Le scorciatoie di macOS (Cmd+O, Cmd+S, …) passano per `M-x`, con i loro hook,
il loro passo di undo e la macro in registrazione, e si rifiutano mentre un
prompt è aperto. I tasti si traducono in `src/gui/keys.rs`.
Con Ctrl o Alt vince il testo che la tastiera riporta, se c'è, perché la
punteggiatura dipende dalla disposizione dei tasti; il testo di AltGr, e quello
non ASCII di Option, resta testo da scrivere. egui prende per sé Ctrl-C, Ctrl-X
e Ctrl-V e li consegna come Copy, Cut e Paste: Copy e Cut tornano `C-c` e
`C-x`, e sono `kill-ring-save` e `kill-region` solo con Shift o su macOS;
Paste incolla con Shift o su macOS, altrimenti è `C-v`. Canc, Ins, Inizio,
Fine, PagSu, PagGiù e i tasti da F1 a F12 arrivano al core con il loro nome
(`special_key`), come dal terminale, e fanno ciò che le mappe dicono.

Il disegno usa una griglia di celle come il terminale, un carattere per cella;
gli stili delle evidenziazioni si fondono con quelli del testo sotto, dove la
TUI ridisegna sopra. Il testo che un metodo di input sta componendo si disegna
al cursore, e il rettangolo del cursore passa a egui, che vi apre la finestra
del metodo di input. Il cursore ha la forma che la vista chiede; senza una
richiesta, un riquadro nel modo normale di vim e una barra altrimenti.

`WindowFront` dichiara `scaled_text` (@capacita): una vista di scala diversa
da 1 si disegna in una griglia di celle `scale` volte più grandi di quelle
del frame, che parte dall'angolo del suo `rect`, con un font `scale` volte
più grande; così il testo, il margine e il cursore. Il bordo e la riga di
stato restano nella griglia del frame, e ogni parte si taglia alle celle del
frame che ha, oltre le quali una riga di testo più grande può arrivare.

Gli attributi si disegnano come nella TUI, con ciò che egui sa fare: un indice
con l'RGB del tema, l'attenuato a metà strada verso lo sfondo, l'invisibile
nel colore dello sfondo, il barrato con la riga di egui, le sottolineature
come forme sotto il testo (`underline`): una o due righe, un'onda, punti o
trattini. Il lampeggio si disegna fermo (@term-schermo). Un glifo che il font
non ha si cerca nei font di riserva, in quest'ordine (`fallback_paths`,
`font_definitions`): i file di `--fallback-font`, nell'ordine dato; per ogni
genere di `SYSTEM_FONTS` --- CJK, poi simboli --- il primo dei file noti su
Linux, macOS e Windows che c'è; poi gli altri font di egui. Solo font di
glifi monocromatici: egui non disegna quelli a colori, come le emoji. Un file
di `--fallback-font` che non si legge è un errore, come quello di `--font`;
uno del sistema è un font in meno.

== Il front-end e le sue capacità <front-end>

`Backend` è ciò che un front-end chiede all'editor (@remoto-schermo);
`FrontEnd` (`src/front_end.rs`) è ciò che l'editor deve sapere del
front-end, e le chiamate che avviano l'editor su di lui. Lo realizzano
`TerminalFront` (`src/tui/mod.rs`), con la dimensione del terminale meno le
righe delle barre e il canale su cui il ciclo aspetta, e `WindowFront`
(`src/gui/app.rs`), con `FIRST_SIZE` finché il primo aggiornamento non
misura la griglia e con il contesto di egui.

#ref-table(
  columns: (3.6cm, 1fr),
  header: ([Metodo], [Che cosa dice]),
  [`capabilities()`], [Ciò che il front-end sa disegnare, un `Capabilities`; per default nulla oltre una griglia di celle di una sola misura.],
  [`first_size()`], [La dimensione del frame, in celle, prima di ogni fotografia.],
  [`waker()`], [La funzione che sveglia il ciclo quando l'editor cambia qualcosa che il ciclo non aspetta; la chiamano i thread dell'editor.],
  [`start(core)`], [Già scritto: avvia `core`, un `Backend`, su questo front-end.],
)

`start` chiama, in quest'ordine: `Backend::declare` con le capacità, perché
già la prima fotografia si compone per loro; `Backend::first_size`, che per
`Local` scrive `frame-width` e `frame-height` e per `Remote` manda il primo
`Resize`, che attacca il client; `on_background_change` con il waker. Il
server di una sessione non è un `FrontEnd`: non disegna, e dichiara
all'editor ciò che i suoi client hanno in comune.

=== Le capacità <capacita>

`Capabilities` (`ui/front_end.rs`, pubblico in `lib.rs`) dice ciò che un
front-end sa disegnare oltre una griglia di celle di una sola misura, ognuna
un carattere. Ogni capacità è un campo, spento in `Default`, che è ciò che è
un front-end che non dichiara nulla; il tipo è `non_exhaustive`, così un
front-end fuori dal crate parte da `Capabilities::default()` e la accende con
un metodo, come `with_scaled_text`. Oggi ne ha una, `scaled_text`: il testo
di una finestra disegnato in celle più grandi o più piccole di quelle del
frame, che `WindowFront` dichiara e `TerminalFront` no (@zoom). Sul filo è
il codice 1, con un byte, 1 per acceso; il Lisp la legge con
`(frame-capability 'scaled-text)`. Una capacità nuova vi si aggiunge senza
toccare i front-end che non la usano.

`EditorState` le tiene in `capabilities`, un `Mutex` foglia: `set_capabilities`
le sostituisce, `capabilities` ne restituisce una copia, e la composizione le
legge prima dei suoi lock. `Local::declare` chiama `set_capabilities`;
`Remote::declare` manda la cornice `Capabilities` (@remoto-protocollo). Il
server tiene quelle che ogni client ha dichiarato e, a ogni giro del ciclo,
dà all'editor quelle comuni ai client attaccati (`Capabilities::common`):
cambiano quando un client si attacca, dichiara o se ne va, e allora la
fotografia si ricompone. Senza client attaccati, nessuna.

Le decisioni:

+ *Il front-end dichiara, l'editor compone.* Ciò che dipende da come un
  front-end disegna lo decide la composizione, che ha lo scorrimento, gli a
  capo e il mouse; il front-end dice soltanto che cosa sa disegnare, e
  disegna ciò che riceve. Scartato: un front-end che adatta da sé una
  fotografia composta per un altro, che diventerebbe un secondo compositore.
+ *Dati, non chiamate.* Le capacità sono un valore che si copia e si manda
  sul filo: in una sessione il front-end è in un altro processo, e l'editor
  non può chiamarlo mentre compone. Il costo è che una capacità deve potersi
  dire con un valore. Scartato: metodi del trait chiamati dalla composizione.
+ *Non variabili Lisp.* Come `frame-width`, avrebbero potuto essere
  variabili che il front-end imposta; ma un `setq` direbbe allora al
  terminale che sa disegnare ciò che non sa.
+ *Si cresce solo con un default.* Il trait prende soltanto metodi con
  un'implementazione di default, e `Capabilities` soltanto campi spenti: un
  front-end scritto prima continua a compilare e a essere trattato com'era.
  Sul filo una capacità è un codice con il suo valore, e chi legge salta i
  codici che non conosce: una capacità nuova non cambia `SCREEN_PROTOCOL`, e
  un server che non la conosce compone come se fosse spenta.
+ *In una sessione, ciò che hanno in comune.* I client attaccati vedono la
  stessa fotografia, quindi si compone per ciò che tutti sanno disegnare. Il
  costo è che un terminale attaccato accanto a una finestra le toglie ciò che
  sa in più, finché resta. Scartato: le capacità dell'ultimo client che ha
  scritto, come per la dimensione, che darebbero a un terminale fotografie
  che non sa disegnare.

`capabilities_tests` prova che l'editor parte senza capacità e che la
cornice passa il filo e salta le voci che non conosce; `front_end_tests` che
`start` dichiara e dà al frame la sua prima dimensione; `text_scale_tests`
che `scaled_text` passa il filo e che `common` è l'_e_ dei campi, e
`server_tests` che una sessione scala il testo solo mentre ogni client
attaccato lo sa disegnare.

== La scala del testo <zoom>

Come in Emacs con `C-x C-+`, il testo di un buffer si può disegnare più
grande o più piccolo di quello del frame, in ogni finestra che lo mostra. La
scala è del buffer, `Buffer::text_scale`: un numero di passi, come
`text-scale-mode-amount` di Emacs, 0 per la misura del frame, sotto zero più
piccolo. Ogni passo moltiplica la misura per `text-scale-mode-step`, 1,2 per
default, come in Emacs; un valore che non sia maggiore di 1 e al più 4 vale
1,2. I passi si
tengono dove la misura resta tra un quarto e quattro volte quella del frame
(`text_scale_steps_within`, in `ui/text_scale.rs`): ±7 con il passo di
default. La scala resta quando il buffer si rilegge e quando cambia modo.

La legge e la scrive il Lisp: `buffer-text-scale` e `set-buffer-text-scale`
(`primitives/text_scale.rs`), per nome di buffer, e `mouse-wheel-text-scale`,
per la finestra sotto il puntatore. Sopra di esse `text-scale.lisp` fa i
comandi di Emacs: `text-scale-increase`, `text-scale-decrease`,
`text-scale-set` e `text-scale-adjust`, che `C-x C-+`, `C-x C-=`, `C-x C--` e
`C-x C-0` eseguono. `text-scale-adjust` lascia, come in Emacs, un'offerta:
una keymap transitoria in cui `+`, `=`, `-` e `0`, con o senza Ctrl,
continuano, e il primo tasto che non lega la toglie e va avanti, come se
l'offerta non ci fosse (`set-transient-keymap` con `'release`). L'offerta
non si mette sopra una domanda o un filtro, come i tasti di ripetizione
(`transient_holds_keys`). Perché `C--` nell'offerta rimpicciolisca e non
cominci un argomento negativo, il lettore dell'argomento prefisso lascia
alla keymap transitoria i tasti che lega, come già a quella del buffer
(`transient_key_claims`, in `editor/keys.rs`).

Quanto è grande il testo lo decide la composizione, solo se il front-end ha
dichiarato `scaled_text` (@capacita): `ComposeSettings::text_scale_step` è
allora il passo, altrimenti niente, e `window_scale` dà 1 a ogni finestra. In
una finestra di scala $z$ il rettangolo resta in celle del frame, ma il testo
si compone in una griglia di celle della finestra, $z$ volte più grandi: ne
stanno $floor(W\/z)$ in $W$ colonne del frame (`scaled_cells`, almeno una).
Il margine si conta in celle della finestra, e toglie al rettangolo tutte le
colonne del frame in cui arriva, $ceil(g z)$ (`frame_cells`); la riga di
stato e il bordo restano del frame. La vista porta la scala (`scale`), e
`Window` la registra con `text_frame_rows`, le righe del frame del testo,
per il mouse. Una piccola tolleranza (`ROUNDING`) tiene a 6 colonne del
frame, non a 7, un margine di 5 celle in scala 1,2: in `f32` il prodotto è
6,0000002. Il prompt in fondo al frame non ha scala: le sue righe si
contano per la domanda e per ciò che si scrive.

Un terminale in un buffer in scala è una griglia più piccola o più grande:
`terminal_view` dimensiona la pty con le celle della finestra, e il programma
riceve un `SIGWINCH` come quando la finestra cambia misura (@term-disegno).
La rotella che va al programma ne riporta la cella con `cell_in`, nelle
stesse celle.

Una flottante ha la misura che le ha dato chi l'ha aperta, in celle del
frame, attorno a ciò che mostra. Con il testo in scala ne tiene altrettante
delle sue: `float_rect` (in `ui/text_scale.rs`) la fa più grande o più
piccola attorno al suo centro, $ceil(w z)$ per $ceil(h z)$, poi la sposta
perché resti, con il bordo che le si disegna intorno, nel rettangolo delle
finestre affiancate, e solo se nemmeno così ci sta la taglia. Una cella in
più si mette prima del centro, a sinistra e sopra. La composizione delle
flottanti, in `editor/frame.rs`, ne fa le righe su una griglia delle sue
celle, mai più grande di quella chiesta, e scrive nella sua `Window` il
rettangolo e la scala disegnati, che `FloatingWindow::drawn_rect` dà al
mouse fino al frame dopo. Il rettangolo chiesto resta in
`FloatingWindow::rect`, dove la flottante torna con la scala a 0. Ogni
flottante si apre su un buffer nuovo, quindi alla misura del frame, come il
minibuffer di Emacs: cresce se la si ingrandisce mentre è aperta, con
`C-x C-+` o con Ctrl e la rotella sopra di lei.

Il mouse ritrova la cella della finestra sotto il centro di quella del frame
(`in_cells`, @mouse); Ctrl con la rotella esegue `mouse-wheel-text-scale`
sulla finestra sotto il puntatore, come `mouse-wheel-text-scale` in Emacs. La
finestra grafica disegna la vista nelle sue celle, con un font $z$ volte più
grande (@gui); il terminale, che non dichiara la capacità, non la vede mai
diversa da 1. Il passo si vede comunque nella riga di stato: `%n` lo
aggiunge dopo i modi minori, come " +2", quando non è 0 (@riga-di-stato).

Le decisioni:

+ *La compone il core.* Il buffer ha la scala, la composizione ne fa le
  righe, e il front-end disegna ciò che riceve, solo più grande. Scartato:
  mandare la scala al front-end e lasciargli comporre, che dovrebbe rifare lo
  scorrimento, gli a capo, il cursore e il mouse con un'altra larghezza,
  diventando un secondo compositore, con il core che non saprebbe più quale
  riga è sullo schermo.
+ *Una capacità, non un parametro da ignorare.* Un front-end che non sa
  disegnare celle di un'altra misura riceve le righe composte per il frame,
  non righe composte per un'altra larghezza da tagliare o allungare. Il costo
  è che in una sessione un terminale attaccato toglie la scala a tutti,
  finché resta.
+ *Per buffer, come Emacs.* `C-x C-+` e Ctrl con la rotella cambiano il
  buffer, in ogni finestra che lo mostra; la misura di tutto il frame resta
  ai pulsanti − e + della finestra grafica. Diversamente da Emacs, che azzera
  `text-scale-mode-amount` cambiando modo maggiore, la scala resta: qui un
  modo si cambia anche rileggendo il file.
+ *Il margine scala con il testo.* I numeri di riga accanto a un testo grande
  restano alla sua altezza; la riga di stato no, perché è della finestra, non
  del buffer.
+ *Una flottante cresce attorno al suo centro.* Chi la apre la misura per
  ciò che mostra, e con il testo in scala ne deve mostrare altrettanto: il
  core ne ingrandisce il rettangolo, senza che il minibuffer, il backtrace o
  chi chiama `make-floating-window` sappiano della scala. Dal centro, perché
  il minibuffer è centrato, e una finestra che crescesse da un angolo
  uscirebbe dal frame da quella parte. Scartati: la scala dentro lo stesso
  rettangolo, che taglierebbe proprio ciò per cui era stato scelto, e una
  misura calcolata dal Lisp con il fattore, che ogni chiamante dovrebbe
  ricordarsi di fare.
+ *Tra un quarto e quattro volte.* Più piccolo il testo non si legge, più
  grande una finestra tiene poche celle; i passi si fermano lì, e un passo
  in più non cambia nulla.
+ *`C-x C--` ignora l'argomento prefisso.* È legato a `(text-scale-adjust
  -1)`, un'espressione, perché l'editor non ha `last-command-event` con cui
  `text-scale-adjust` saprebbe quale tasto l'ha chiamato. `C-u C-x C-+` vale
  quattro passi; per rimpicciolire di più si usa `text-scale-decrease`.
+ *Il mouse ha la precisione della cella del frame.* Con il testo più
  piccolo del frame una cella del frame copre più celle della finestra, e un
  clic trova quella sotto il suo centro.

`text_scale_tests` prova l'aritmetica dei passi e delle celle, che senza la
capacità la vista resta nelle celle del frame, la griglia, il margine e la
pty di una finestra in scala, il clic, Ctrl con la rotella, una flottante
che cresce attorno al centro e resta nel frame, il mouse che la trova dove è
disegnata, i tasti e l'offerta, l'argomento prefisso, la riga di stato e le
primitive; i test della finestra grafica che vi disegna il cursore in una
cella della sua misura e che Ctrl con + non ne cambia la misura, e quelli
del server che la scala segue i client attaccati.

== Il mouse <mouse>

Con `mouse-mode` attivo la TUI chiede al terminale di riportare il mouse.
`handle_mouse_event` traduce l'evento in un `Hit` (testo di una finestra, riga
di stato, separatore, flottante, niente), e da lì in un
comando: clic per
spostare il punto e il focus, doppio clic, trascinamento per selezionare (con
scorrimento automatico ogni 60 ms oltre il bordo), trascinamento di un
separatore o di una riga di stato per ridimensionare, rotella per scorrere la
finestra sotto il puntatore, clic destro per il menu contestuale (@menu). La
barra delle tab non è del frame: i clic su di essa li risolve il front-end
che la disegna, e tornano al core come `TabBarAction` (@barra-tab).
Risponde `true` solo se ha cambiato qualcosa. Il secondo clic di un doppio
clic chiede ai modi del buffer, i minori prima, la proprietà
`double-click-command`: se uno la ha, esegue quel comando, come `<ret>` in un
elenco, invece di `mouse-select-word`, che seleziona la parola sotto il
puntatore. Le
domande sulle finestre --- che cosa c'è sotto il puntatore, il trascinamento in
corso, l'ultimo clic --- le fa a `windows.rs`; il punto di un clic diventa una
colonna del buffer in `buffer_column`, che compone la sola riga cliccata,
perché il testo virtuale fa di una colonna sullo schermo un'altra colonna nel
buffer. In una finestra con il testo in scala la cella del frame diventa la
cella della finestra sotto il suo centro (`in_cells`, in `managers/windows.rs`),
e la riga di stato si riconosce dalle righe del frame (`text_frame_rows`),
non da quelle del testo; una flottante, dove l'ultimo frame l'ha disegnata
(`drawn_rect`). Ctrl con la rotella sul testo o su una flottante esegue
`mouse-wheel-text-scale`, che cambia la scala del buffer della finestra sotto
il puntatore, anche sopra un terminale, senza spostare il focus né il punto
(@zoom). I comandi sono in `primitives/mouse.rs`, e si registrano senza
specifiche degli argomenti: i loro argomenti li passa `handle_mouse_event`, non
un prompt.

== I menu <menu>

I menu sono due: la barra dei menu e il menu contestuale. L'editor tiene ciò
che contengono, li risolve quando si aprono ed esegue la voce scelta; come si
disegnano e come si percorrono è del front-end, che non riceve altro che una
descrizione.

#ref-table(
  columns: (4.2cm, 1fr),
  header: ([Tipo], [Che cosa è]),
  [`MenuEntry` (`managers/menus.rs`)], [Una voce come il Lisp l'ha registrata: `Item` (etichetta, comando, condizione), `Submenu`, `Separator` (con un'etichetta che comincia con `--`), `Generated` (una funzione che dà le voci all'apertura).],
  [`Menus` (`managers/menus.rs`)], [Il compartimento: le voci della barra, quelle che ogni modo mette sulla barra, quelle del menu contestuale di ogni buffer e quelle di ogni modo; le azioni dell'ultima barra e dell'ultimo menu contestuale risolti, con il loro numero; il `MenuRequest` in attesa.],
  [`MenuOwner` (`managers/menus.rs`)], [Di quale menu registrato si parla: `Bar(None)` la barra dell'editor, `Bar(Some(modo))` i menu che un modo mette sulla barra, `Context(None)` e `Context(Some(modo))` il menu contestuale.],
  [`Menu`, `MenuItem` (`ui/menu.rs`)], [Un menu risolto: le etichette, se una voce si può scegliere, i tasti dello stesso comando, un `MenuItemId` per ogni azione.],
  [`MenuItemId`], [Il numero del menu risolto e l'indice dell'azione: l'id di un menu risolto di nuovo dopo non vale più.],
  [`MenuRequest`], [Il menu che l'editor chiede di aprire, di quale genere (`Context`, `Bar { open }`) e dove; viaggia nella fotografia.],
)

#canvas(height: 6.4cm)[
  #node(3.0cm, 0.5cm, 5.2cm, 0.8cm, [`menu-bar-add`, `context-menu-add`,\ `…-dynamic`: voci in `Menus`])
  #carrow((3.0cm, 0.9cm), (3.0cm, 1.6cm))
  #node(3.0cm, 2.0cm, 5.2cm, 0.8cm, [clic destro, `menu-bar-open`,\ un clic sulla barra della TUI])
  #carrow((3.0cm, 2.4cm), (3.0cm, 3.1cm))
  #node(3.0cm, 3.55cm, 5.2cm, 0.9cm, [`menu_bar` / `context_menu`: voci copiate,\ condizioni valutate, tasti cercati], fill: paper)
  #carrow((5.6cm, 3.55cm), (8.4cm, 3.55cm), label: [`request_menu`], dy: -8pt)
  #node(11.2cm, 3.55cm, 5.6cm, 0.9cm, [`FrameSnapshot.menu`:\ un `MenuRequest`, su un frame], fill: accent.lighten(85%))
  #carrow((11.2cm, 4.0cm), (11.2cm, 4.7cm))
  #node(11.2cm, 5.15cm, 5.6cm, 0.9cm, [il front-end disegna e percorre:\ `OpenMenus` (TUI), `egui::Popup` (GUI)])
  #carrow((8.4cm, 5.15cm), (5.6cm, 5.15cm), label: [`run_menu_item(id)`], dy: -8pt)
  #node(3.0cm, 5.15cm, 5.2cm, 0.8cm, [`run_command_form`: un passo\ di undo, gli hook, `last-command`], fill: paper)
]

Registrare una voce è un'operazione del compartimento: `Menus::add` cammina
lungo il percorso di etichette, crea i sottomenu mancanti e mette la voce dopo
le altre, o al posto di quella con la stessa etichetta. Risolvere è della
facciata (`editor/menus.rs`): copia fuori le voci, rilascia il lock, apre un
budget di comando e valuta le condizioni, chiama le funzioni delle voci
generate, cerca per ogni comando i tasti più corti nelle keymap del buffer
corrente e numera le azioni; poi rimette nel compartimento le azioni, con il
loro numero. Un menu contestuale mette in fila i gruppi del modo maggiore, dei
modi minori accesi, nell'ordine in cui si sono accesi, e di ogni buffer, con un
separatore tra due gruppi; `tidy` toglie i separatori in testa, in coda e
doppi, e un sottomenu vuoto si toglie, tranne i menu della barra.

La barra si compone per il buffer per cui è: il corrente o, mentre un prompt è
aperto, quello da cui il prompt si è aperto (`*minibuffer-previous-buffer*`),
così che la barra non cambi a ogni `M-x`. `Menus::bar_places` mette in fila
quattro gruppi: i menu dell'editor tranne quelli che `menu-bar-final-items`
nomina, quelli del modo maggiore, quelli dei modi minori accesi, nell'ordine in
cui si sono accesi, e infine i menu dell'editor che `menu-bar-final-items`
nomina, nel suo ordine (all'inizio `("Help")`). Tra due gruppi non vuoti c'è un
separatore, che la barra disegna: File Edit Buffers │ Rust │ LSP │ Help.
`bar_for` ne copia fuori le voci per `menu_bar`, che le risolve come ogni altro
menu; `bar_labels` ne dà le etichette alla fotografia senza valutare Lisp, un
separatore come `--`, con le stesse regole di `tidy`, così che l'etichetta a un
indice sia la voce allo stesso indice della barra risolta. Un modo mette i suoi
menu sulla barra con `menu-bar-add` e la parola chiave `:mode`, che vale anche
per `menu-bar-add-dynamic` e `menu-bar-remove`.

Un clic destro, in `handle_mouse_event`, esegue `mouse-set-point` se non cade
nella selezione, poi chiede il menu contestuale nella cella del clic;
`menu-bar-open` e `context-menu-open` chiedono la barra o il menu al punto, e
il front-end sceglie dove. `request_menu` non chiede nulla mentre un prompt è
aperto, né per un menu vuoto. Il front-end prende la richiesta dalla
fotografia, apre il menu e, quando si sceglie una voce, chiama
`run_menu_item`, che rifiuta un id scaduto, una voce disattivata e qualunque
voce mentre un prompt è aperto.

La TUI (`src/tui/menu.rs`) mette la barra sulla riga sopra le finestre, mentre
`menu-bar-mode` è acceso, e i menu in riquadri sopra il frame. `OpenMenus` è la
pila dei riquadri aperti, il primo quello aperto, gli altri un sottomenu del
precedente, con la barra risolta quando sono stati aperti da lei; `key` e
`click` ne dicono il risultato (`Outcome`: restare, chiudere, eseguire un id) e
il ciclo esegue. Un clic sulla riga della barra, a menu chiusi, risolve la
barra in quel momento e apre il menu dell'etichetta. Un separatore della
barra è una riga verticale di una cella, nella faccia `menu-disabled`: un clic
su di lui non apre nulla, e le frecce lo saltano. La GUI usa i menu di
egui, come dice @gui.

=== Le decisioni <decisioni-menu>

+ *L'editor tiene i menu, il front-end li disegna.* Un menu è la stessa cosa
  in un terminale e in una finestra, ma un terminale lo disegna a caratteri e
  una finestra con i suoi strumenti. L'editor dà una descrizione e un id per
  ogni azione. Scartato un menu fatto di finestre e buffer dell'editor, che
  avrebbe imposto la forma del terminale alla finestra.
+ *La barra della TUI è fuori dal frame.* La riga della barra è della TUI come
  il pannello della barra dei menu è della GUI: il core compone un frame di una
  riga più basso e non sa che c'è. Scartata una riga riservata dal core, che
  la GUI, con la sua barra, avrebbe lasciato vuota.
+ *Nella GUI il menu contestuale si apre al rilascio.* Un popup di egui si
  chiude a un clic fuori di lui, e il rilascio che completa il clic destro
  che lo ha aperto è proprio un clic fuori: aperto alla pressione, si
  chiudeva al frame dopo. Si apre al rilascio, come i menu contestuali di
  egui; la TUI lo apre alla pressione, perché lì il rilascio, a menu aperto,
  non conta.
+ *La GUI non ha più una barra dei comandi.* I suoi pulsanti ripetevano il
  menu File e pochi altri comandi; restano i pulsanti della dimensione del
  testo, che sono della finestra e non dell'editor.
+ *Un menu si risolve quando si apre, non a ogni frame.* Le condizioni e le
  voci generate sono Lisp, e la fotografia non valuta Lisp: porta solo le
  etichette della barra, che non costano nulla.
+ *Una voce si esegue per id, e l'id scade.* Il front-end non tiene Lisp: un
  `MenuItemId` torna all'editor, che sa che cosa esegue. Un id vale finché il
  suo genere di menu non si risolve di nuovo; la barra e il menu contestuale
  tengono ciascuno le proprie azioni, così un clic destro non invalida un
  menu della barra aperto nella GUI.
+ *Una voce si esegue come un tasto.* Da `run_command_form`: un passo di undo,
  gli hook, `last-command`; un nome di comando passa da `call-interactively` e
  chiede i suoi argomenti come `M-x`.
+ *La stessa etichetta sostituisce.* Ricaricare un modulo non deve raddoppiare
  le sue voci; per questo anche i separatori hanno un'etichetta, e due
  separatori di un menu ne hanno due diverse.
+ *Una voce di un comando che non c'è si disattiva.* Un modulo tolto con
  `default-configuration-skip` lascia le sue voci senza comando: grigie, non
  un errore alla scelta.
+ *Il menu contestuale comincia dal buffer.* Le voci del modo vengono prima di
  quelle di ogni buffer: ciò che riguarda il punto cliccato è più vicino al
  puntatore. Emacs mette prima Annulla e gli appunti; qui si è preferito
  l'ordine degli editor grafici.
+ *Il doppio clic in un elenco è una proprietà del modo.* Un modo dice quale
  comando esegue il doppio clic con `double-click-command`, come dice
  `tab-width`. Scartati i tasti del mouse nelle keymap, che avrebbero chiesto
  un nuovo genere di tasto a tutto il percorso dei tasti per un uso solo.
+ *I menu dei modi stanno tra quelli dell'editor e Help.* Come in Emacs, con
  la sua `menu-bar-final-items`: i menu di tutti i buffer prima, quelli che
  cambiano con il buffer in mezzo, l'aiuto in fondo, dove lo si cerca.
  Scartato un segnaposto da mettere nella barra con `menu-bar-add`, che
  avrebbe chiesto a chi la riempie di sapere dove va.
+ *Un separatore tra i gruppi della barra.* Si vede dove finiscono i menu
  dell'editor e dove cominciano quelli del buffer. Nella fotografia è
  un'etichetta che comincia con `--`, come i separatori che il Lisp registra,
  e nessun menu ne ha una così: scartato un tipo nuovo, che avrebbe cambiato
  ogni front-end per dire una cosa sola.
+ *Un modo dice i suoi menu con una parola chiave.* `:mode` a `menu-bar-add`,
  `menu-bar-add-dynamic` e `menu-bar-remove`: le stesse primitive per la barra
  dell'editor e per quella di un modo. Scartate primitive parallele, come
  quelle del menu contestuale, che avrebbero raddoppiato i nomi da imparare.
+ *Durante un prompt la barra resta quella del buffer di prima.* Il buffer
  corrente, mentre si scrive in un prompt, è quello del prompt, che non ha
  menu: la barra perderebbe e ritroverebbe i menu del buffer a ogni `M-x`.

== Le decisioni <decisioni-frame>

+ *Una fotografia sola, presa tutta insieme.* I lavori, i thread dei comandi
  di shell e quelli di `spawn` cambiano lo stato mentre il front-end disegna:
  un renderer che leggesse sei lock in sei istanti comporrebbe un frame mai
  esistito. `snapshot` legge tutto sotto i lock, senza I/O, e il disegno viene
  dopo, senza lock.
+ *`snapshot` prende le finestre in scrittura.* Comporre una finestra ne sposta
  lo scorrimento per tenere visibile il punto: disegnare cambia lo stato. Va
  bene finché disegna un thread solo; per comporre più frame in parallelo,
  quel raccordo dovrebbe diventare un passo dopo ogni comando.
+ *L'editor dice al front-end quando ridisegnare.* Quasi tutto cambia per un
  evento, ma un messaggio scade, la colorazione arriva, un lavoro riempie un
  buffer: il front-end chiede `next_redraw_in` e riceve una durata sola, e un
  secondo front-end ha lo stesso comportamento chiedendo la stessa cosa.
  `None` è la risposta comune, e un editor fermo non costa nulla.
+ *L'area messaggi cresce con il messaggio, e la decide il core.* Un messaggio
  di più linee scritto su una riga sola mostrerebbe `␊` al posto degli a capo
  e ne taglierebbe quasi tutto. Le righe le sceglie `snapshot`, che deve
  comunque sapere quante toglierne alle finestre prima di comporle; i
  front-end disegnano `echo_area` com'è, e un terzo front-end non ripete la
  regola. Il tetto, un quarto del frame come in Emacs, evita che un'uscita
  lunga si prenda lo schermo; ciò che non entra si conta sull'ultima riga, e
  con `message` resta nel log (`C-h e`). Anche le linee lunghe vanno a capo,
  dentro lo stesso tetto: tagliata dal front-end, una domanda dell'area
  messaggi perdeva la coda, che è dove dice come rispondere.
+ *Le flottanti non hanno margine né riga di stato.* Una flottante è un prompt
  o una striscia di scelte, poche righe lette e chiuse: numerarle non dice
  nulla, e il bordo dice già che cosa sono.
+ *Il mouse calcola dove, un comando decide che cosa.* Dove cade un clic
  dipende dal layout e dallo scorrimento di ogni finestra, e lo calcola
  l'editor; che cosa significa passa dai comandi come un tasto: un passo di
  undo, un `post-command-hook`, un nome che `M-x` e il log conoscono, un
  legame che il Lisp può cambiare.
+ *Un clic chiude la selezione.* Una regione va dal mark al punto, e spostare
  il punto ne sposta un capo: senza questo, ogni clic con una selezione aperta
  ne trascinerebbe il capo dove si è cliccato, anche lontano, e lascerebbe una
  selezione su mezzo file che nessuno ha chiesto. Il mark si disattiva e non si
  cancella: `exchange-point-and-mark` ci torna.
+ *Un trascinamento continua nella finestra in cui è cominciato.* Il seguito e
  la fine di un trascinamento si risolvono prima di chiedere che cosa c'è sotto
  il puntatore: dopo poche righe il puntatore è spesso su un'altra finestra o
  fuori dal frame, e una selezione che cambiasse buffer a metà non sarebbe una
  selezione.
+ *`mouse-mode` vale per ogni front-end.* `handle_mouse_event` lo controlla da
  sé, non solo dove il terminale accende la cattura: una finestra grafica, che
  riceve sempre il mouse, gli ubbidisce allo stesso modo.
+ *La fotografia cresce di un campo, mai di un lock del renderer.* Ciò che un
  front-end deve sapere entra in `FrameSnapshot`: un renderer che leggesse lo
  stato da sé tornerebbe a vedere un frame mai esistito. Il tema è nella
  fotografia per la stessa ragione: disegnare non tocca nulla di condiviso, e la
  fotografia sa i suoi colori.
+ *L'input in sospeso e l'offerta della keymap transitoria sono campi propri.*
  Un messaggio dice che cosa è successo, e scade; questi dicono che cosa è vero
  ora, e restano finché lo è. L'offerta prende il posto del messaggio, e non
  entra nell'input in sospeso, che finisce con il trattino della sequenza.
+ *La colorazione in corso e gli appunti viaggiano nella fotografia.* Il colore
  arriva da solo, a passi: un renderer fermo su un evento dormirebbe con il file
  ancora in bianco e nero, e `colouring_pending` gli dice di tornare. Gli
  appunti di sistema li raggiunge solo il front-end, che ha un terminale o una
  finestra: il testo si prende una volta, con la fotografia, e il front-end lo
  consegna.
+ *Righe, non linee.* Una `Row` ricorda la linea che mostra, ma non c'è un
  genere di riga che nessuno crea: una decorazione su una riga sua, o una linea
  spezzata su più righe, saranno un produttore nuovo di righe, non un caso in
  più di questa.
+ *Nessuna mappa per le righe semplici.* Il caso comune è una riga senza
  testo virtuale, senza tab e senza caratteri larghi: la colonna è la cella, e
  la riga non tiene nulla (`columns: None`); per una riga ASCII lo dice un
  controllo sui byte. Solo le altre tengono, per ogni colonna, la cella in cui
  comincia e quante ne prende.
+ *Un tipo per le evidenziazioni in colonne del buffer.* `BufferHighlight` e
  `Highlight` hanno gli stessi campi e un significato diverso: con un tipo solo,
  un'evidenziazione non portata sullo schermo si disegnerebbe sfasata del testo
  virtuale e dello scorrimento, senza errori. E `place` è il solo punto che le
  porta: mappare, scorrere e tagliare in un posto solo, per le tre fonti.
+ *La finestra ricorda ciò che l'ultimo frame ha deciso.* Il rettangolo, le
  righe di testo, il margine, come lo scorrimento: i comandi e il mouse li
  leggono tra un frame e l'altro, e un clic e il disegno non possono non
  concordare, perché leggono la stessa cosa. Un rettangolo vuoto è una finestra
  non ancora disegnata, che nessun clic trova.
+ *Un punto per finestra.* Due finestre sullo stesso buffer sono due viste, e
  ognuna resta dove la si è lasciata. Il punto si scrive nella composizione,
  per le finestre che lo seguono, e non si salva all'uscita da ogni comando, che
  avrebbe troppi posti da cui uscire. Mostrare un altro buffer dimentica punto e
  scorrimento: l'offset 4000 di un file non dice nulla di un altro.
+ *Le divisioni fisse.* `FirstFixed` tiene larga la lista di dired mentre la
  finestra cresce; `SecondFixed` tiene la striscia aggiunta in basso, come
  `split-window-right` con una dimensione in Emacs. `SplitPath` esiste perché
  le divisioni non hanno un id: si trovano per la strada dalla radice.
+ *L'albero non ha misure.* Le misure le dà `split_rects` a ogni composizione:
  nessuna finestra è troppo piccola da dividere, e l'ultima finestra non si
  chiude. Trascinare una riga di stato o un separatore cambia la divisione
  senza cambiarne il genere, con un minimo di 2 righe e 4 colonne; la riga di
  stato fa da confine tra due finestre impilate, e l'ultima in basso non è un
  confine, perché sotto c'è l'area messaggi. Un frame piccolo può comunque
  dividere una finestra più piccola di così.
+ *Il margine ha una larghezza minima, non adatta.* Adattato al numero di righe,
  il testo scivolerebbe di una colonna appena un file supera le 99 righe o
  scende sotto le 100; con un minimo resta fermo, e si allarga solo se serve.
  Sotto le 8 colonne di testo i numeri non si mostrano: sarebbero quasi tutto
  ciò che la finestra mostra.
+ *Una cella del margine per riga, anche oltre la fine.* Celle e righe vanno a
  coppie per indice, e nessun renderer disegna i numeri di righe che non ci
  sono più. `gutter_columns` risponde con una larghezza, zero per nessuna, non
  con un `Option`: chi la usa fa la stessa cosa nei due casi.
+ *Il margine e la riga di stato stanno fuori dal rettangolo del testo.* Lo
  scorrimento, il cursore e le evidenziazioni non sanno del margine, e un
  renderer che non conosce il margine disegna tutto dov'era. La larghezza del
  margine è dichiarata perché la riga di stato lo attraversa, e una finestra
  senza righe non ha celle da cui misurarlo.
+ *Seguire il punto solo quando si muove.* Se lo scorrimento seguisse il punto a
  ogni frame, la rotella sarebbe ricondotta subito dov'era: come in Emacs,
  scorrere è guardare altrove finché non si dice dove si è. Mentre la tastiera è
  in una flottante seguono il punto anche le finestre senza il focus: durante
  una ricerca incrementale il punto si muove nel buffer sotto, e un `C-s` che
  portasse la corrispondenza fuori dallo schermo sembrerebbe fermo.
+ *Ricomporre, non aggiustare.* Quando lo scorrimento cambia le righe si
  compongono di nuovo: correggere le righe già composte sarebbe una seconda
  implementazione del layout, da tenere d'accordo con la prima.
+ *L'ordine delle evidenziazioni è una precedenza.* Un overlay batte il colore,
  perché una diagnostica su una parola chiave deve vedersi; la regione batte
  tutto, perché ciò che si è selezionato si deve vedere. Le evidenziazioni sono
  una lista di eccezioni accanto alle righe, non celle con uno stile: una riga
  senza evidenziazioni è una stringa.
+ *Le impostazioni si leggono prima dei lock, e viaggiano insieme.* Il Lisp ha
  lock suoi, e la composizione gira con quelli delle finestre e dei buffer già
  presi; `ComposeSettings` le porta come un gruppo, al posto di una firma di
  otto argomenti.
+ *La composizione legge la cache dei colori, non colora.* Un file grande si
  apre senza colore e si colora mentre lo si guarda: colorare nella composizione
  bloccherebbe il primo frame sul file intero.
+ *Il renderer prende la fotografia, mai l'editor.* Così l'I/O avviene senza
  lock, e il disegno potrà passare su un thread suo senza rivedere ogni
  funzione. `render_to` scrive in qualunque `Write` perché i test leggano le
  sequenze che produce, per esempio dove finisce il cursore.
+ *Il cursore per ultimo, i separatori per primi.* Ogni riga scritta sposta il
  cursore del terminale, e l'area messaggi lo lascerebbe alla fine del suo
  testo. Una linea tra le finestre occupa una colonna che nessuna finestra
  affiancata usa, e una flottante deve poterla coprire.
+ *Ogni riga del rettangolo si riempie fino alla larghezza.* Così una flottante
  è opaca, e il buffer sotto non si vede tra le sue righe corte; costa nulla,
  perché gli spazi stanno nella stessa stringa. Le evidenziazioni si ridisegnano
  sopra le righe: una riga semplice è una sola scrittura. La riga di stato è
  larga anche sul margine: una barra con una tacca non è una barra.
+ *Gli appunti escono con OSC 52.* L'editor non sa quale programma degli appunti
  ci sia (`pbcopy`, `xclip`), e via SSH un programma scriverebbe gli
  appunti della macchina remota. La sequenza finisce con ST e non con BEL perché
  tmux lo passa senza trattamenti. Gli appunti non si leggono con OSC 52: molti
  terminali lo disattivano, e la risposta arriverebbe mescolata ai tasti; entrano
  con l'incolla. Il base64 è scritto a mano: venti righe, dove un crate sarebbe
  una dipendenza in più per un alfabeto.
+ *Nel dubbio, meno colori.* La profondità si legge da `COLORTERM` e `TERM`, e
  si indovina in basso: un terminale a 24 bit che riceve un indice della
  tavolozza mostra un colore vicino, mentre uno a 16 colori che riceve una
  sequenza a 24 bit non mostra nulla di utile. La tavolozza è la tabella
  `NAMED_COLORS` del core, una sola: il colore di una voce è quello che l'utente
  ha dato al suo terminale. Con 256 colori vince il più vicino tra il cubo e la
  scala di grigi, che rende meglio i grigi.
+ *La finestra grafica passa da dove passa il terminale.* Tasti e Lisp, non le
  primitive chiamate da Rust: vim, le macro e gli hook vedono tutto, e la barra
  dei comandi è `M-x` con i suoi hook, il suo undo e la sua macro.
+ *Ctrl-V resta dell'editor.* È la pagina in giù di Emacs e il blocco visivo
  di vim: incollare con Ctrl-V li toglierebbe a tutti e due. Incolla
  Ctrl+Shift+V su Linux e Windows, e Cmd+V su macOS. Con gli appunti vuoti
  egui-winit non manda la pressione di Ctrl-V, e allora il rilascio vale `C-v`.
  egui-winit manda un evento di tasto per ogni pressione, e il testo solo
  quando Ctrl non è premuto: lo stesso tasto non si scrive due volte.
+ *La griglia di celle.* La finestra disegna come un terminale, un carattere per
  cella: la fotografia è fatta di righe e colonne, e il mouse e le
  evidenziazioni parlano in colonne. Dove la TUI ridisegna sopra, la finestra
  fonde gli stili, perché non può riscrivere una cella.
+ *Un frame legge l'input una volta.* `update` può essere chiamato di nuovo
  per lo stesso frame, e gli eventi letti una seconda volta premerebbero due
  volte lo stesso tasto: `last_input_frame` ricorda il frame già letto.

// ===========================================================================
= Macro di tastiera <macro>
// ===========================================================================

Una macro registra #emph[tasti], non comandi: `C-u 5`, un tasto letto da
`read-key-sequence` e perfino un tasto non associato fanno parte di ciò che
l'utente ha premuto. `handle_key_event` chiama `record_keys` nei punti in
cui un tasto viene consumato. La riproduzione (`replay_keys`) rimanda i tasti a
`handle_key_event`, con un `OneGroup` per ripetizione, e si ferma al primo
comando fallito, confrontando `command_errors` prima e dopo ogni tasto. Una
macro che richiama macro può annidarsi fino a 16 livelli (`MAX_DEPTH`).

Le primitive stanno in `primitives/macros.rs`. `define-kbd-macro` fa di una
stringa di tasti un comando con un nome: una funzione Lisp il cui corpo chiama
`kmacro-call-keys` con la stringa, e la cui docstring dice quali tasti preme.
Una stringa che non si legge come sequenza di tasti è rifiutata subito. Il
contatore (`kmacro-insert-counter`, `kmacro-set-counter`, `kmacro-counter`)
sta nel compartimento accanto ai tasti. `kmacro-insert-counter` legge la sua
larghezza con `args::width` (@lettori-argomenti), prima che il contatore vada
avanti, e mette gli zeri a mano: `format!` va in panic con una larghezza oltre
65 535.

== Le decisioni <decisioni-macro>

Tre decisioni sulla macro stanno con il suo compartimento (@decisioni-stato):
una macro registra tasti, registrazione e riproduzione stanno insieme, le
riproduzioni annidate hanno un tetto. Le altre sono della facciata, e
l'ultima delle primitive.

+ *La riproduzione passa dalla porta dei tasti.* Ogni tasto registrato torna a
  `handle_key_event`, la stessa porta di un tasto del terminale: un secondo
  dispatcher sarebbe un secondo insieme di regole su argomenti prefisso, keymap
  transitorie, catture e prompt, tenuto in passo a mano. Il prezzo è il
  rientro, ed è già pagato: il carburante conta la profondità e solo lo scope
  più esterno ricarica, così i comandi di una riproduzione spendono il budget
  della riproduzione.
+ *Una riproduzione si ferma al primo comando fallito.* Ogni tasto dopo un
  errore sarebbe premuto in uno stato che la registrazione non ha mai visto.
  `run_command_form` non restituisce l'errore --- un tasto non ha un chiamante
  a cui restituirlo ---: `report_error` incrementa `command_errors`, che la
  riproduzione confronta prima e dopo ogni tasto. Un conteggio, che nessuno
  deve azzerare.
+ *Nessun tasto interrompe una riproduzione.* Il ciclo non legge tasti: è
  dentro un comando, e il thread che consegnerebbe `C-g` è quello che lo
  esegue. Una macro che richiama sé stessa la ferma il tetto di profondità,
  non il budget: ogni livello è una vera chiamata attraverso il gestore dei
  tasti, e lo stack finirebbe molto prima, interrompendo il processo. Per lo
  stesso motivo una riproduzione disegna un frame solo, quando il comando
  restituisce.
+ *Un gruppo di undo per ripetizione.* Ogni ripetizione ha il suo timbro e il
  suo `OneGroup`: venti ripetizioni sono venti passi, e una macro andata storta
  alla diciannovesima si riporta indietro fino lì.
+ *Una macro con un nome è una funzione Lisp.* Un comando qui è una funzione
  Lisp, e una macro costruita come chiusura Rust sarebbe invisibile a
  `describe-function` e a tutto ciò che legge una definizione; la sua docstring
  dice i tasti, che sono tutto ciò che c'è da sapere di lei. Una stringa
  sbagliata si rifiuta quando si definisce la macro, perché quando la si esegue
  l'unica cosa da dire sarebbe che una macro che nessuno vede è vuota.

// ===========================================================================
= Le primitive dell'editor <primitive>
// ===========================================================================

== Il registro

Ogni modulo di `primitives/` ha una funzione `install(into: &Registry)` che
registra le sue primitive con `into.function(nome, puntatore, DOC)` o, per i
comandi, `into.command(nome, puntatore, specifiche, DOC)`.
`install_primitives` chiama tutti i moduli. La macro `primitive!` genera la
firma richiesta da `LispPrimitive`; `args.rs` contiene i lettori degli argomenti
(@lettori-argomenti).

Ogni docstring comincia con la firma, nella forma `(nome ARG):` seguita da una
frase: è ciò che mostrano i comandi di aiuto. `doc_faithfulness_tests`
confronta ciò che l'aiuto racconta con l'editor reale; `primitive_shape_tests`
verifica le forme condivise dalle primitive, come il controllo dell'arità.

#ref-table(
  columns: (2.8cm, 0.8cm, 1fr),
  header: ([Modulo], [N.], [Contenuto]),
  [`movement`], [20], [Movimenti per carattere, riga, parola e paragrafo, ai bordi della riga e del buffer, `goto-line`; il punto come numero (`point`, `goto-char`, `current-column`).],
  [`buffers`], [18], [Creare, cambiare, chiudere buffer; contenuto; sola lettura; dati appesi (`buffer-put`, `buffer-get`).],
  [`windows`], [15], [Dividere, chiudere, scegliere, scorrere finestre; `recenter`, `display-buffer-at-bottom`, finestre flottanti.],
  [`killing`], [14], [Le kill, `kill-ring-save`, `yank`, `yank-pop`, `kill-new` e il resto del kill ring.],
  [`loading`], [9], [`require`, `provide`, ciò che è caricato e da dove, `eval-after-load`, i plugin (@moduli-lisp).],
  [`verbs`], [14], [Maiuscole, spazi, righe vuote, unione e duplicazione di righe, trasposizioni, `zap-to-char`.],
  [`macros`], [12], [Registrazione e riproduzione delle macro, contatore.],
  [`minibuffer`], [12], [`minibuffer-read`, conferma, annullamento, completamento, storia.],
  [`replace`], [12], [`query-replace`, `replace-string`, le loro versioni con le espressioni e i verbi di una vista.],
  [`results`], [11], [Le liste di posti: leggerle, percorrerle con `next-error`, attaccarne una da Lisp, mostrarle.],
  [`commands`], [10], [`call-interactively`, `M-x`, `register-command` e il registro dei comandi.],
  [`isearch`], [10], [La ricerca incrementale: i quattro comandi che la cominciano e ciò su cui gira.],
  [`rectangle`], [10], [Operazioni sui rettangoli.],
  [`syntax_table`], [10], [La tabella sintattica, `syntax-class`, `matching-delimiter` e le domande allo scanner: `syntax-ppss`, `balance-point`, `bounds-of-enclosing-list`.],
  [`region`], [9], [Mark e regione, `keyboard-quit`.],
  [`workers`], [9], [`define-worker`, `background-call`, `stop-worker`, `running-workers`, `emit-event`, le opzioni dello scheduler, `work-list`.],
  [`files`], [8], [Aprire, salvare, rileggere e recuperare un file; `write-file`.],
  [`match_data`], [8], [`string-match`, i dati della corrispondenza, `regexp-opt`.],
  [`completion`], [7], [`completion-at-point`, le sue fonti, `buffer-words`, `bounds-of-thing-at-point`.],
  [`edits`], [7], [Le due porte; `self-insert`, `insert`, l'incolla, `insert-newline`, `delete-region`, `delete-char`, `delete-backward-char`.],
  [`file_names`], [7], [Percorsi resi assoluti e smontati, `list-dir`, `match-list`, il completamento dei nomi dei file.],
  [`filesystem`], [7], [Esistenza, cancellazione e rinomina di file, `directory-files-recursive`, `read-file-to-string`.],
  [`help`], [7], [Ciò che serve all'aiuto: `key-binding`, `where-is`, `keymap-bindings`, `read-key-sequence`. I comandi `describe-*` sono in `help.lisp`.],
  [`indentation`], [7], [Lettura e scrittura del rientro, `indent-width`, `indent-line`, Tab con cycling e `newline-and-indent`.],
  [`sexp`], [7], [Movimenti e kill per espressioni bilanciate, `up-list`, `down-list`.],
  [`comments`], [6], [Commentare e decommentare.],
  [`keymaps`], [6], [`define-key`, `set-local-keymap`, le keymap transitorie, `define-repeat-key`, `repeat`.],
  [`mouse`], [6], [Clic, trascinamenti e rotella.],
  [`theme`], [6], [Le facce e i loro stili, da `set-face` a `list-colors`.],
  [`overlays`], [5], [Overlay: farli, cercarli, toglierli.],
  [`quit`], [5], [`quit`, `save-some-buffers` e le loro risposte.],
  [`undo`], [5], [`undo`, `redo`, `undo-boundary`, `undo-join`, `set-undo-limit`.],
  [`ask`], [4], [Domande sì/no con keymap transitoria.],
  [`diagnostics`], [4], [`log`, `all-logs`, `backtrace`, `set-echo-message`.],
  [`environment`], [4], [`getenv`, `setenv`, `path-separator`, `data-directory`.],
  [`modes`], [4], [`make-mode`, `add-hook`, `remove-hook`, `add-auto-mode`.],
  [`shell`], [4], [Comandi di shell, in background o fino alla fine; `parse-overstrike`.],
  [`text_scale`], [4], [La scala del testo di un buffer, letta, scritta e cambiata dalla rotella; `frame-capability` (@zoom).],
  [`virtual_text`], [4], [Testo virtuale: metterlo, cercarlo, toglierlo.],
  [`evaluation`], [2], [`eval-file`, `eval-string-top-level`.],
  [`grammar`], [2], [`add-syntax-rule`, `add-syntax-region`.],
  [`occur`], [2], [`occur--scan`, `grep--scan`: le ricerche che fanno una lista.],
  [`fuzzy`], [1], [`fuzzy-filter`.],
  [`scan`], [1], [`scan-buffer`: tutte le corrispondenze di un modello in un buffer, come voci di una lista di risultati.],
)

Il totale è 331, a cui si aggiungono le 86 primitive di base dell'interprete.
I nomi li elenca l'editor stesso: `C-h a` cerca fra tutti, e `C-h f` ne
descrive uno.

== Le primitive di modifica <primitive-modifica>

Le primitive che cambiano il testo o spostano il punto stanno in tredici file,
uno per concetto. Tutte cambiano il testo soltanto dalle due porte, e `undo` e
`redo` dalla terza (@due-porte), e nessuna prende il lock di un altro compartimento dentro la
closure di un buffer: chiede prima ciò che le serve, lavora nella closure e
riferisce dopo (@ordine-lock).

#ref-table(
  columns: (3.1cm, 1fr),
  header: ([File], [Contenuto]),
  [`edits.rs`], [Le due porte (`insert_text`, `delete_range`) e la terza di undo e redo (`replay`), `changed`, `edited`; le primitive che inseriscono e cancellano caratteri: `self-insert`, `insert`, `insert-pasted-text`, `insert-newline`, `delete-region`, `delete-char`, `delete-backward-char`.],
  [`undo.rs`], [`undo`, `redo`, `undo-boundary`, `undo-join`, `set-undo-limit` (@undo).],
  [`movement.rs`], [Il movimento per carattere, riga, parola e paragrafo, ai bordi della riga e del buffer, `goto-line`; il punto come numero; le funzioni che dicono dove finiscono una parola, una riga, un paragrafo.],
  [`killing.rs`], [Le kill, da `kill-line` a `kill-region`; `kill-ring-save`, `yank`, `yank-pop`, `kill-new` e il resto dell'anello; `cut_out`.],
  [`sexp.rs`], [Il movimento per espressioni bilanciate, dentro e fuori dalle liste, e le due kill di espressioni.],
  [`indentation.rs`], [Lettura e scrittura del rientro; consultazione delle regole, Tab con cycling e `newline-and-indent`.],
  [`verbs.rs`], [Maiuscole, spazi, righe, trasposizioni, `zap-to-char`.],
  [`region.rs`], [Il mark e la regione, `keyboard-quit`.],
  [`rectangle.rs`], [I comandi sui rettangoli, la cui geometria è in `text/rectangle.rs` (@rettangoli).],
  [`comments.rs`], [Commentare e decommentare.],
  [`macros.rs`], [Registrare e riprodurre i tasti, e il contatore (@macro).],
  [`match_data.rs`], [`string-match` e i dati della corrispondenza.],
  [`scan.rs`], [`scan-buffer`.],
)

I conteggi si leggono con `movement_count`, in `args.rs`: un numero con il
segno, per i movimenti e per le cancellazioni, dove un conteggio negativo fa
la stessa cosa nell'altra direzione, come in Emacs: `(kill-word -1)` è
`backward-kill-word`, `(delete-char -1)` cancella il carattere prima del
punto. Non ha un limite, perché non serve: ogni passo si ferma al bordo del
buffer, e un conteggio enorme vuol dire «fin dove si può». Chi lo somma a una
posizione lo fa saturando, come `delete-char`.

Dove il buffer ha `overwrite-mode` acceso (`OVERWRITE_MODE`, @mod-overwrite),
`self-insert` non inserisce: `overwrite_at_point` toglie dopo il punto tanti
caratteri quanti ne scrive, senza passare la fine della riga, e poi inserisce
il testo, con le due porte e nello stesso comando, quindi in un solo passo di
undo. Un a capo si inserisce sempre; `insert`, l'incolla e `insert-newline`
non guardano il modo.

Le due porte restituiscono `false` in un buffer in sola lettura, e chi le
chiama lo deve dire: `edited(ctx, happened)` scrive «Buffer is read-only»
nell'area messaggi e risponde nil, chiamata dopo la closure, perché l'area
messaggi è un compartimento a sé. La usano le primitive di `edits.rs`,
`kill-region`, `yank`, `yank-pop` e `indent-line-to`. Per tutti gli altri un
rifiuto delle porte alza un segno del thread (`take_refusal`), che
`run_command_form` legge alla fine del comando e dice con lo stesso messaggio:
le kill, i verbi e i commenti, e ogni comando scritto in Lisp, lo dicono senza
doverselo ricordare. I rettangoli e `kmacro-insert-counter` chiedono prima se
il buffer è in sola lettura, e in quel caso non fanno nulla: niente blocco
conservato, punto fermo, contatore che non avanza.

=== Muovere il punto <movimento>

`movement.rs` ha due parti. Le funzioni sul testo conoscono solo
`BufferTrait`: `goto_offset`, `line_length`, `line_bounds`, `is_blank_line`,
`is_word_char`, `word_forward`, `word_backward`, `paragraph_forward` e
`paragraph_backward`. Le usano le primitive del file, e con loro le kill, i
verbi, i commenti, i rettangoli, il mouse e le liste di risultati. Una parola
è una sequenza di lettere, cifre e trattini bassi, senza una tabella sintattica
da interrogare; un paragrafo finisce alla riga vuota che lo segue.

`primitives/subword.rs` condivide tra movimento e cancellazione i confini
alternativi degli identificatori. `forward` e `backward` ricevono il buffer:
con `subword-mode` spento delegano a `word_forward` e `word_backward`;
acceso, separano minuscola/maiuscola, lettere/cifre e acronimi (`HTTP|Server`).
Leggono caratteri e restituiscono offset in caratteri, anche per Unicode.
I separatori sono una stringa letterale, senza espressioni regolari: `_` per
default, `-` soltanto se scelto; le altre punteggiature separano le parole.
Il valore globale `subword-separators` si legge prima del lock; un attachment
Lisp `lisp:subword-separators` di tipo stringa lo sostituisce nel buffer.
Le scansioni saltano le serie di separatori e si fermano a inizio/fine testo
anche con conteggi enormi. Le primitive gestiscono segno e zero con lo stesso
`movement_count` di prima; le kill passano da `cut_out`, mantenendo undo e
kill ring. I verbi di maiuscole e trasposizione usano ancora le parole intere:
condividere i confini dei quattro comandi di movimento/cancellazione evita
che una kill prenda più di quanto attraversa il movimento corrispondente,
senza cambiare il significato degli altri verbi.

`forward-char` e `backward-char` si muovono per offset, quindi attraversano un
fine riga come `C-f`. `next-line` e `previous-line` tengono una #emph[colonna
obiettivo]:

#estratto("primitives/movement.rs")[
```rust
// Chiesti prima del lock del buffer: sono altri compartimenti.
let continuing = ctx.last_command_is("next-line") || ctx.last_command_is("previous-line");
let remembered = ctx.goal_column();
let goal = ctx.with_current_buffer_mut(|buf| {
    let (line, col) = buf.text.cursor_pos();
    let goal = match (continuing, remembered) {
        (true, Some(goal)) => goal,      // in una serie: la colonna di partenza
        _ => col,                        // altrimenti quella del punto
    };
    // ... la riga di arrivo, limitata al buffer
    buf.text.cursor_move(target, goal);  // limita la colonna alla riga
    goal
});
ctx.set_goal_column(Some(goal));
```
]

Il punto come numero --- `point`, `point-min`, `point-max`, `goto-char`,
`line-number-at-point`, `current-line`, `current-column` --- serve al codice
che ha calcolato una posizione invece di descrivere un movimento: un risultato
di ricerca, un posto salvato. Conta in caratteri, come il mark, la regione e la
storia dell'undo, e una colonna è un carattere, anche un tab, che sullo
schermo può prendere più celle (@righe).

=== Uccidere e incollare <uccidere>

Ogni kill toglie il testo che il movimento con lo stesso nome attraversa,
chiedendo alla stessa funzione dove finisce: `kill-word` chiede `word_forward`,
`kill-paragraph` `paragraph_forward`, `kill-sexp` lo scanner. Una kill mette
nell'anello ciò che toglie, una cancellazione (`delete-char`,
`delete-backward-char`, `delete-region`) lo scarta, come in Emacs.

Le kill di testo passano da `cut_out`, che cancella con `delete_range` e
restituisce ciò che ha tolto, o niente se il buffer ha rifiutato. L'anello lo
riceve dopo la closure del buffer:

#estratto("primitives/killing.rs")[
```rust
primitive!(kill_word, args, env, ctx, {
    let count = repeat_count(args)?;          // fuori: un `?` nella closure
    let killed = ctx.with_current_buffer_mut(|buf| {
        let from = buf.text.cursor_pos_1d();
        let to = word_forward(&buf.text, from, count);
        cut_out(buf, from, to)                // il testo tolto, o ""
    });
    ctx.kill(killed, Direction::Forward, &env);  // il lock del buffer è reso
    Ok(ELispExp::nil())
});
```
]

`kill-region` e `kill-ring-save` prendono la regione con `require_region`, di
`region.rs`. `kill-ring-save` disattiva il mark: copiare non è una modifica, e
nient'altro lo farebbe. `yank-pop` sostituisce il testo appena incollato con la
voce precedente, togliendo e rimettendo attraverso le porte. Se accodare a una
voce o aggiungerne una nuova lo decide il compartimento `KillYank`, e il
rettangolo ucciso sta in un campo suo (@kill-ring).

=== Espressioni e indentazione <espressioni-indentazione>

I comandi sulle espressioni --- `forward-sexp`, `backward-sexp`, `kill-sexp`,
`backward-kill-sexp`, `up-list`, `backward-up-list`, `down-list` --- leggono
la tabella sintattica del modo prima del lock del buffer, perché
`current_syntax_table` legge il buffer per sapere il suo modo. Poi chiedono
allo scanner di `modes/sexp.rs` (@modi), che riparte dal punto di ripresa più
vicino della cache di scansione (`scan_resume`) invece che dall'inizio del
buffer. Una parola si riconosce guardando i caratteri, un'espressione
lessicando il testo con la tabella: una `)` in una stringa o in un commento è
testo, e lo stesso testo si muove in modo diverso in due modi.

La colonna giusta per una riga resta una domanda sulla lingua: la primitiva
`indent-line` consulta `indent-function` sul simbolo del modo e, se non c'è,
usa `previous-indentation`. `indent-for-tab-command`, anch'essa Rust, consulta
anche l'eventuale `indent-levels-function`: una lista di colonne alternative,
ordinata e deduplicata dal nucleo. Il primo Tab applica il suggerimento; Tab
consecutivi scelgono il livello inferiore e, al minimo, tornano al massimo.
La cronologia dei comandi distingue un Tab consecutivo da una nuova richiesta.
Le regole leggono soltanto il buffer, senza lock mantenuti durante Lisp, e il
punto si ripristina anche se segnalano un errore. `indent-line-to` scrive solo
spazi attraverso le porte, in un passo di undo. Return e le regioni applicano
solo il suggerimento; il cycling è esclusivamente un'operazione interattiva.

=== I verbi <verbi>

I verbi --- `upcase-word`, `capitalize-word`, `just-one-space`,
`delete-blank-lines`, `join-line`, `transpose-chars`, `zap-to-char` e gli altri
--- sono poche lettere di chirurgia, e trovano le parole con le funzioni di
`movement.rs`: `M-t` traspone esattamente ciò che `M-f` attraversa. Ogni verbo
dice nella sua docstring dove lascia il punto. I verbi delle maiuscole, con una
regione, lavorano sulla regione e lasciano il punto dov'è; senza, lavorano
sulla parola dopo il punto e lo lasciano dopo di essa. `join-line` chiede alla
tabella sintattica se un carattere apre o chiude, per non mettere uno spazio
dopo un'apertura o prima di una chiusura.

Quasi tutti passano da `replace_span`, che sostituisce un tratto e mette il
punto dove il verbo vuole. `delete-trailing-whitespace` no: `delete_trailing`
toglie molti tratti, dall'ultima riga alla prima perché ognuna resti dove è
stata misurata, sposta il punto della lunghezza di ogni tratto che lo precede
o lo porta all'inizio di quello in cui si trovava, e, per tutto il buffer con
`delete-trailing-lines`, toglie prima le righe vuote in fondo, fino al primo
a capo dopo l'ultimo carattere che non è uno spazio. Il modulo `whitespace`
(@mod-whitespace) chiama questa stessa primitiva dal `before-save-hook` del
suo modo minore, con gli estremi espliciti del buffer anche se c'è una regione
attiva. Il Rust che salva conosce solo il protocollo degli hook
(@file-su-disco), non il nome del modo di pulizia.

La pulizia precede lo snapshot: ciò che si scrive è ciò che si vede e undo
può riportare il testo com'era. Le copie periodiche restano copie del buffer.
`zap-to-char` legge il suo carattere con una cattura di tasti (@cattura),
armata con il nome di `zap-to-char--do`: la cattura cita ciò che riceve prima
di chiamarlo, e un simbolo si cerca tra le funzioni.

=== Mark e regione <regione>

`set-mark` mette il mark e lo attiva; con INCLUSIVE i caratteri alle due
estremità sono nella regione, come in una selezione modale. `region-beginning`,
`region-end`, `kill-region` e `kill-ring-save` senza una regione attiva danno
un errore, «The mark is not set now, so there is no region».
`exchange-point-and-mark` funziona anche con un mark non più attivo, e limita
la sua posizione alla lunghezza del testo: un mark inattivo non segue le
modifiche, e può indicare oltre la fine. `keyboard-quit` abbandona una
sequenza di tasti o un argomento prefisso a metà e disattiva il mark; non
ferma un comando che gira.

=== Più modifiche in un comando <modifiche-multiple>

I comandi dei commenti e dei rettangoli fanno più modifiche in un comando, e
ogni modifica sposta gli offset di tutto ciò che viene dopo. Le due famiglie
fanno la stessa cosa: calcolano le modifiche una volta, sul testo com'è, e le
applicano dall'ultima alla prima, quando gli offset di ciascuna non sono stati
spostati da nessuna di quelle ancora da fare. Commentare tre righe applicando
dall'alto le aperture calcolate all'inizio le mette tutte sulla prima:

#block(breakable: false)[#ref-table(
  columns: (1.4cm, 1fr, 1fr),
  header: ([Passo], [Dall'alto], [Dal basso]),
  [---], [`ab\ncd\nef`, aperture a 0, 3, 6], [lo stesso],
  [1], [a 0: `// ab\ncd\nef`], [a 6: `ab\ncd\n// ef`],
  [2], [a 3: `// // ab\ncd\nef`], [a 3: `ab\n// cd\n// ef`],
  [3], [a 6: `// // // ab\ncd\nef`], [a 0: `// ab\n// cd\n// ef`],
)]

I commenti mettono le loro modifiche in un elenco ordinato, che `apply`
applica al contrario; poi rimette il punto dove l'utente stava, calcolandolo
dallo stesso elenco, perché il buffer non sa che i caratteri cresciuti davanti
al punto vanno contati.

`replace-regions` (in `primitives/replace.rs`) offre lo stesso `apply` al
Lisp: una lista di `(START END TEXT)` nel testo di adesso, in qualunque
ordine. La primitiva le ordina per inizio e poi per fine, senza scambiare
quelle uguali, così un inserimento all'inizio di una sostituzione le va
davanti, e gli inserimenti in uno stesso punto restano nell'ordine dato.
Rifiuta prima di toccare il testo un intervallo fuori dal buffer, due che si
sovrappongono e il buffer in sola lettura. Ogni sostituzione diventa un
`Edit::Delete` dell'intervallo e un `Edit::Insert` alla sua fine: alla fine,
così le regole del punto di `apply` sono già quelle giuste. Il punto davanti
resta dov'è, quello dentro va all'inizio, quello alla fine o dopo si sposta
con il testo. Un `boundary` dell'undo prima e uno dopo fanno della lista un
passo suo, anche nel mezzo di un comando. La grafia viene dal modo (`set-comment-syntax`), che la
colorazione, `forward-sexp` e lo scanner leggono dallo stesso posto: un modo
che non ha detto nulla riceve un messaggio, e un linguaggio con soli commenti
a blocco riceve le righe avvolte in uno. Decommentare toglie l'apertura e lo
spazio che il comando aveva messo, non di più: `//   x` tiene l'indentazione
che era dentro il commento.

I rettangoli calcolano gli span una volta (`spans`, @rettangoli) e
`each_line` li percorre dal basso. Inserire allunga prima una riga corta fino
alla colonna (`insert_at_edge`); `clear-rectangle` non allunga nulla;
`yank-rectangle` aggiunge in fondo al buffer le righe che mancano al blocco, e
su una riga dove il blocco ha una stringa vuota non scrive spazi. Ogni comando
che cambia il buffer lascia il punto all'angolo in alto a sinistra;
`copy-rectangle-as-kill` lo lascia dov'è. In un buffer in sola lettura i
comandi che cambiano il testo lo chiedono prima di tutto
(`refused_if_read_only`): un rifiuto a metà lascerebbe conservato per
`yank-rectangle` un blocco mai tolto, che lo yank duplicherebbe.

=== I dati della corrispondenza <dati-corrispondenza>

`string-match` ha la forma di Emacs: risponde dove comincia la corrispondenza
e lascia i gruppi nei #emph[dati della corrispondenza], che `match-beginning`,
`match-end`, `match-string` e `match-data` leggono dopo, e `set-match-data`
riscrive. Il prezzo è uno stato che sopravvive alla chiamata: una funzione
chiamata tra la corrispondenza e la lettura può sovrascriverlo, e la risposta è
quella di Emacs, `save-match-data` (in `commands.lisp`). `string-match-p`
non scrive nulla.

I dati stanno in una variabile del thread, `MATCH_DATA`: un passo di un lavoro
Lisp, sul thread dell'esecutore (@sfondo), non cambia ciò che un comando sta
per leggere, mentre i lavori sullo stesso thread li condividono, e lì la
risposta è di nuovo `save-match-data`. Le posizioni sono caratteri, come per
`substring` e `length`: il motore dà byte, e `search` li converte. È diversa da
Emacs la sintassi delle espressioni: i gruppi si scrivono `(...)`, non
`\(...\)`, perché il motore è quello della ricerca (@ricerca), lineare perché
senza lookahead e senza backreference.

`regexp-opt`, nello stesso file, fa di una lista di parole un modello solo, che
corrisponde a ognuna, con i caratteri speciali protetti, in un gruppo che non si
conta; le grammatiche dei modi ne fanno le loro parole chiave.

=== `scan-buffer` <scan-buffer>

`scan-buffer` dà a Lisp `Pattern::scan` (@ricerca): tutte le corrispondenze in
un passaggio, per occur, grep o un linter che legge il proprio output. Risponde
`(TRUNCATED ENTRIES)`, con le voci nella forma delle liste di risultati
(@risultati), `(KIND SOURCE LINE COLUMN OFFSET TEXT MATCH-START MATCH-END)`,
costruite dalle stesse due funzioni, `Entry::new` ed `entry_form`. Si ferma a
`LIMIT` corrispondenze, 10 000 se nessuno lo dice, e allora TRUNCATED è `t`.

== File, buffer, finestre e domande <primitive-interfaccia>

Le altre primitive stanno anch'esse in un file per concetto. I comandi di shell
e i lavori Lisp sono nel capitolo sul lavoro in background (@comandi-shell,
@lavori-lisp).

#ref-table(
  columns: (3.1cm, 1fr),
  header: ([File], [Contenuto]),
  [`files.rs`], [Visitare un file e riscriverlo: `find-file`, `save-buffer`, `write-file`, `revert-buffer`, `recover-file`, con le metà che le loro domande chiamano una volta risposte; `write_buffer` (@file-su-disco).],
  [`file_names.rs`], [I nomi dei file dal Lisp: `list-dir`, `file-name-completions`, `expand-file-name` e le funzioni che smontano un nome, sopra quelle di `paths.rs` (@nomi-file); la directory di lavoro, `working-directory`, `cd` e `pwd` (@directory-di-lavoro).],
  [`filesystem.rs`], [Il disco: `file-exists-p`, `delete-file`, `rename-file`, `directory-files-recursive`, `read-file-to-string` (@disco); `locate-dominating-file`, `locate-dominating-file-forget` e `locate-dominating-file-generation` (@risalita); `file-index` e `file-index-forget` (@indice-file).],
  [`environment.rs`], [`getenv`, `getenv-names`, `setenv`, `path-separator`, `data-directory`.],
  [`quit.rs`], [`quit` e `save-some-buffers`, e `has_unsaved_work`, che dice se chiudere un buffer perderebbe qualcosa.],
  [`buffers.rs`], [Creare, cambiare, leggere e chiudere buffer; i valori Lisp appesi a un buffer; ciò che un buffer dice di sé.],
  [`windows.rs`], [Dividere, chiudere, scegliere e scorrere le finestre, `recenter`, le finestre flottanti.],
  [`tabs.rs`], [Le tab: elencarle, crearle, sceglierle, rinominarle, spostarle e chiuderle, e i loro dati, `tab-put` e `tab-get` (@le-tab).],
  [`mouse.rs`], [I comandi di un clic, di un trascinamento e della rotella (@mouse).],
  [`ask.rs`], [Le domande: `y-or-n`, `yes-or-no`, e `ask_with_keys` per chi ne fa di sue.],
  [`args.rs`], [I lettori degli argomenti, che usano tutti gli altri file.],
  [`shell.rs`], [I comandi di shell (@comandi-shell).],
  [`processes.rs`], [I processi dialoganti (@processi-dialoganti). Ciò che ogni processo avviato ha in comune --- l'avvio, il gruppo, l'arresto, i segnali --- è in `host/` (@processi-figli).],
  [`workers.rs`, `lisp_job.rs`], [I lavori Lisp e le opzioni dello scheduler (@lavori-lisp).],
)

=== I nomi dei file <nomi-file>

Le funzioni sui nomi stanno in `paths.rs`, accanto alle directory
dell'editor; le primitive che le offrono al Lisp in `primitives/file_names.rs`.

`expand_path_in` fa di un nome un percorso assoluto: espande `~` con `HOME`, o
con `USERPROFILE` se `HOME` manca, lo risolve rispetto a una directory se è
relativo, e toglie `.` e `..` per nome, senza chiedere al disco. Ciò che
l'utente scrive passa da `EditorState::expand_path`, che la chiama con la
directory di lavoro (@directory-di-lavoro): ne passano `find-file`,
`write-file`, `eval-file`, le primitive del disco, `list-dir`, la ricerca nei
file, la visita dei risultati e `expand-file-name`, anche per il suo secondo
argomento. `expand_path_from_start` la chiama con la directory in cui l'editor
è partito, per un'impostazione che non deve spostarsi con `cd`: la directory
del salvataggio automatico.

Le altre funzioni smontano un nome senza toccare il disco: `as_directory`
aggiunge il separatore finale, `without_trailing_separator` lo toglie (una
radice lo tiene), `directory_part` e `last_component` dividono all'ultimo
separatore. `directory_entries` e `file_completions` chiedono invece al disco,
e stanno in `host/local.rs` (@smistamento). `directory_entries` elenca in
ordine una directory, che riceve già assoluta, con il separatore dopo ogni
sottodirectory, e `list-dir` può mettere prima le directory. `file_completions` ne prende i nomi che continuano ciò che
è stato scritto, letto nella directory che riceve, come percorsi interi, e i
file nascosti solo dopo un punto: lo usa il completamento del codice `f`, in
`commands.rs`, con la directory di lavoro, e lo offre al Lisp
`file-name-completions`, perché un prompt scritto in un modulo --- la riga `:`
di Vim, per esempio --- completi i nomi con la stessa regola e non con una
copia.

Un nome remoto, `/ssh:[UTENTE@]HOST[#PORTA]:PERCORSO`, resta una stringa come
gli altri: `split_remote` lo divide nel prefisso, fino al secondo `:` (un
indirizzo IPv6 va tra parentesi quadre, `/ssh:[::1]:/tmp`), e nel percorso
dell'host. `expand_path_in`, `relative_path`, `as_directory`,
`without_trailing_separator`, `directory_part`, `last_component` e `folder_of`
di `editor/directory.rs` guardano prima se il nome è remoto: se sì, lavorano
sul percorso con le regole del suo genere, senza `std::path`, e rimettono il
prefisso. Un percorso POSIX passa da `normalise_posix`: anche su Windows `\`
vi è un carattere e non un separatore, e `..` si ferma alla radice remota: un
nome remoto non risale mai nel disco locale. Un nome relativo letto in una directory remota è remoto. Un
percorso che parte dalla home remota --- `~/src`, o nessuno, come `/ssh:dev:`,
che è già una directory --- resta com'è, perché dove sia la sa solo l'host.
`relative_path` nomina un file da una directory solo sullo stesso host.

Un percorso di Windows comincia con l'unità: `/ssh:winbox:C:/Users/leo/x.txt`.
Lo riconosce `is_windows` dalla forma, una lettera e `:` seguiti da un
separatore o da nulla, e le funzioni hanno un ramo suo: `\` e `/` separano
entrambi, `normalise_windows` riscrive il nome con `/` e la lettera
maiuscola, `..` si ferma a `C:/`, che è la radice e tiene il suo separatore,
e `relative_path` tratta l'unità come una radice. `on_host_of` dà il prefisso
anche a un nome con l'unità letto in una directory di Windows, come
`C:\src\a.rs` nell'output di un compilatore. Il saluto dell'agente dice il
genere dei nomi del suo host, `Names`, in un byte dopo gli altri campi, che
un agente più vecchio non scrive ed è allora POSIX; lo legge `same_file`, il
controllo «già visitato», che sui nomi di Windows confronta i percorsi senza
badare alle maiuscole.

+ *La forma, non il saluto, sceglie il ramo.* Le funzioni sui nomi sono pure:
  ricevono una stringa e non sanno di connessioni, e un nome si espande anche
  prima che la sua connessione sia aperta. Un percorso POSIX ha quella forma
  solo se è relativo alla home e la sua prima directory si chiama `C:`. Il
  saluto serve dove la forma non basta, il confronto senza maiuscole, che su
  un host POSIX unirebbe due file diversi. Scartato: un registro globale degli
  host di Windows, letto dalle funzioni pure, che darebbe risposte diverse
  prima e dopo il collegamento.

+ *Un nome assoluto scritto è assoluto, uno ricevuto è dell'host.* In una
  directory remota, `/etc/hosts` scritto in un prompt è ancora il file locale,
  come in Emacs, e così `~/x`: ciò che un nome scritto vuol dire non cambia
  con la directory in cui lo si scrive. Un nome che la macchina remota stampa
  --- una riga di `grep`, l'errore di un compilatore --- è invece di quella
  macchina: `on_host_of(nome, directory)` gli dà il prefisso della directory, e
  la usa la visita delle liste di risultati (@risultati) al posto di
  `expand_path_in`. Costa due letture dello stesso testo, secondo chi l'ha
  scritto. Scartato: un nome assoluto sempre dell'host della directory, che da
  un buffer remoto renderebbe irraggiungibili i file locali.

=== La directory di lavoro <directory-di-lavoro>

Ogni buffer ha una directory, come il `default-directory` di Emacs, e non
c'è una directory di lavoro globale che si sposta: la directory in cui si
legge un nome relativo è sempre quella del buffer corrente. `directory_of`
(`editor/directory.rs`) è l'unico punto che la decide, in quest'ordine: la
directory propria del buffer, `Buffer::directory`, quando ne ha una; la
cartella del file che visita; la directory dell'editor. Quest'ultima, in
`EditorState`, è quella del processo all'avvio e non si sposta più: la segue
solo un buffer senza file né directory propria, come `*scratch*` all'avvio.
La directory del processo non cambia mai: un comando già partito resta dove è
partito, i thread in background non la vedono muoversi, e ogni `EditorState`
dei test ha la sua.

`Buffer::directory` la impostano:

- `new_buffer_as`, per ogni buffer creato senza file: la `default_directory`
  del momento, cioè quella del buffer da cui lo si crea, o la directory di
  ambito dentro `with-directory`. Un prompt, una lista, `*notes*` creati da
  un file leggono i nomi accanto al file. Il minibuffer si crea a ogni prompt
  dal buffer d'origine, e il completamento del codice `f` trova così la
  directory di chi ha chiesto.
- `cd`, con `change_directory`: solo il buffer corrente, o la directory di
  ambito dentro una chiamata. `(cd DIR t)`, o `C-u M-x cd`, passa per
  `change_editor_directory`, che sposta anche la directory dell'editor:
  la seguono `*scratch*` e i buffer senza file né directory propria.
- `set-buffer-directory`, usata da dired per la directory elencata, da
  eshell per quella della shell (OSC 7), e da `project` per i buffer che un
  progetto rivendica (@mod-project).
- `shell-command-start`, per il buffer dell'output (@comandi-shell): il
  comando parte nella directory del buffer corrente, e il suo output la
  tiene.

Un buffer di file non ha di solito una directory propria: segue il file, e
quando ne visita un altro --- `write-file`, sincrono o asincrono --- quella
propria, data da un `cd`, si toglie, sicché torna a seguire il file nuovo.

+ *Per buffer, non globale.* Una directory globale che `cd` sposta, o che un
  hook sposta a ogni cambio di buffer, cambia sotto i piedi di chi lavora:
  bisogna chiedersi spesso dove si è. Derivata dal buffer, la risposta si
  vede nel nome del file o nel tipo del buffer. Scartato: un modo minore di
  progetto che sposta la directory dell'editor a ogni cambio di buffer, che
  ha bisogno di un hook nuovo nel nucleo e resta uno stato da tenere
  allineato.
+ *La cartella del file, anche nei progetti.* `M-!`, `compile`, `grep` e un
  `C-x C-f` relativo partono accanto al file anche dentro un progetto; i
  comandi `C-x p` sono quelli che lavorano alla radice. Così la directory è
  quella che si legge nel percorso del file.

`default_directory` è la directory del buffer corrente, quella in cui
`expand_path` legge un nome relativo e il completamento del codice `f` cerca i
candidati; `working-directory` la restituisce al Lisp, `buffer-directory` dà
quella di un buffer qualsiasi senza la directory di ambito, e `pwd` la scrive
nell'area messaggi. `cd` legge il suo argomento come ogni nome scritto, quindi
`cd ..` sale di un livello, e rifiuta ciò che non è una directory senza cambiare
nulla. La visita di una lista di risultati legge i suoi percorsi nella
directory della lista (@risultati).

Una chiamata può avere una directory sua, per quanto dura: `with-directory`
mette in `SCOPED_DIRECTORY`, un `thread_local` di `editor/directory.rs`, la
directory che riceve, chiama la funzione e rimette ciò che c'era con una
guardia, `DirectoryScope`, anche dopo un errore o un panic; così le chiamate
si annidano. `default_directory` guarda prima lì, poi il buffer corrente, poi
l'editor: la directory di ambito vince anche su quella propria di un buffer, e
resta se la funzione cambia buffer. `directory_of(nome)` non la guarda, perché
risponde per un buffer preciso, come la visita di una lista. `cd` dentro una
chiamata sposta la directory di ambito, e quella del buffer resta.

Ciò che legge `default_directory` all'avvio --- `shell-command-start`, e quindi
`compile`, la ricerca nei file, che si porta la radice già assoluta ---
continua nella directory di ambito dopo il ritorno, senza saperne nulla. Un
lavoro Lisp no, perché i suoi passi girano sull'esecutore: `LispJob` prende
la directory di ambito quando nasce e la rimette intorno a ogni passo e a
`exit`, e `owe_callback` registra quella del thread che la chiama, che
`run_owed_callbacks` rimette intorno alla callback (@lavori-lisp). Un lavoro
nato fuori ne rimette nessuna, e segue l'editor. Non la vede ciò che gira dopo
il ritorno senza essere un lavoro: la risposta a un prompt, un hook, un thread
di `spawn`, che è del linguaggio.

=== Il disco <disco>

Le primitive del disco espandono il percorso che ricevono, chiedono a
`host_of` su quale macchina sta e fanno il lavoro con l'`Host` che risponde,
cioè, per ora, con `host/local.rs` (@smistamento). `directory-entry-count`,
`delete-file`, `rename-file` e `read-file-to-string`, quando non riescono,
rispondono nil e scrivono il motivo nel log. `delete-file` toglie un link
simbolico e mai ciò a cui punta, e una directory piena solo con RECURSIVE;
`rename-file` non sostituisce un file che c'è.

`walk_files` (`host/local.rs`) visita un albero in profondità, con una pila invece della
ricorsione, e restituisce i percorsi relativi alla radice. Non entra nelle
directory che PRUNE nomina, scarta i file che finiscono con uno dei suffissi,
si ferma al limite, e prima di leggere una directory chiede se continuare. La
usano `directory-files-recursive`, che paga un'unità di carburante per ogni
percorso che restituisce, e la ricerca nei file, sul suo thread. L'indice dei
file ha una visita sua, con le regole di esclusione (@indice-file).

=== La risalita <risalita>

`locate-dominating-file` risponde con la directory che, da una directory in su,
contiene uno dei nomi dati: la più vicina, o la più alta con `'topmost`. La
domanda è un `Question` --- la directory di partenza già assoluta, i nomi, quale
delle due --- e `dominating_directory` (`editor/locate.rs`) la risolve
percorrendo gli antenati per nome, senza risolvere i collegamenti simbolici:
la risposta è sempre un prefisso della partenza. La funzione non tocca il disco
da sé: riceve `holds`, che dice se un percorso c'è, e `keep_going`, che chiede
prima di ogni directory. `EditorState::locate` riceve un `Climb`, ciò con cui
la risalita chiede, e la primitiva gli passa l'host della partenza
(@smistamento). Questa macchina risale con `dominating_directory` e
`Host::holds`, che chiede `symlink_metadata` (`host/local.rs`); un'altra
risale tutta in un `Locate` al suo agente (`host::locate`), che percorre gli
antenati allo stesso modo, e la directory che risponde riprende il prefisso
della partenza. I test passano un disco che non risponde finché non lo si
lascia andare.

`Locate`, un campo di `EditorState` con un `Mutex` suo, tiene tre cose: le
risposte date, per domanda, nil compreso; le domande la cui risalita non è
tornata; un contatore, `generation`. Il lock si prende da solo e non si tiene
mai attraverso il disco. `EditorState::locate` fa tutto il resto.

#canvas(height: 5.6cm)[
  #node(2.2cm, 0.8cm, 3.6cm, 0.9cm, [`locate(domanda, attesa)`], fill: accent.lighten(85%))
  #node(7.4cm, 0.8cm, 3.6cm, 0.9cm, [risposta ricordata?])
  #node(13.4cm, 0.8cm, 4.6cm, 0.9cm, [`Known`: nessun disco], fill: paper)
  #node(7.4cm, 2.4cm, 3.6cm, 0.9cm, [già fuori, o \ `CLIMBS` fuori?])
  #node(13.4cm, 2.4cm, 4.6cm, 0.9cm, [`Unanswered`: subito], fill: paper)
  #node(7.4cm, 4.2cm, 3.6cm, 1.1cm, [thread `locate` \ (`spawn_work`)])
  #node(13.4cm, 3.8cm, 4.6cm, 0.7cm, [entro l'attesa: `Known`], fill: paper)
  #node(13.4cm, 4.8cm, 4.6cm, 0.7cm, [oltre: `Unanswered`], fill: paper)
  #node(2.2cm, 4.2cm, 3.6cm, 1.1cm, [al ritorno: registra \ se `generation` è la stessa], fill: paper)

  #carrow((4.0cm, 0.8cm), (5.6cm, 0.8cm))
  #carrow((9.2cm, 0.8cm), (11.1cm, 0.8cm), label: [sì], dy: -8pt)
  #carrow((7.4cm, 1.25cm), (7.4cm, 1.95cm), label: [no], dx: 10pt)
  #carrow((9.2cm, 2.4cm), (11.1cm, 2.4cm), label: [sì], dy: -8pt)
  #carrow((7.4cm, 2.85cm), (7.4cm, 3.65cm), label: [no], dx: 10pt)
  #carrow((9.2cm, 4.0cm), (11.1cm, 3.8cm))
  #carrow((9.2cm, 4.4cm), (11.1cm, 4.8cm))
  #carrow((5.6cm, 4.2cm), (4.0cm, 4.2cm))
]

- *Chi chiama aspetta al più `locate-dominating-file-timeout`.* La risalita
  gira su un thread dedicato (@thread-dedicati), e chi chiama aspetta la sua
  risposta su un canale per quel tempo, un quarto di secondo se
  l'impostazione non dice altro. Scaduto, la primitiva risponde il simbolo
  `timeout`, che non è né una directory né nil.
- *Una risalita lenta si paga una volta.* Il thread continua e, quando torna,
  registra la risposta. Finché è fuori, la stessa domanda risponde
  `Unanswered` subito: nessun secondo thread, nessuna seconda attesa.
- *I thread fermi sono al più `CLIMBS`, quattro.* Con quattro risalite fuori
  ogni altra domanda è rifiutata subito, senza avviare nulla: un disco appeso
  non accumula thread, per quante volte lo si interroghi. Un thread appeso su
  una `stat` resta nel registro del WorkManager, che lo segnala dopo
  `stuck-step` e lo abbandona allo `shutdown`; uno fermato con `cancel` esce
  alla directory seguente e non registra nulla.
- *Dimenticare è esplicito.* `forget_located` toglie le risposte delle domande
  partite da una directory o da sotto --- creare o cancellare un nome in una
  directory cambia la risposta solo per quelle ---, oppure tutte, e sposta
  `generation`: una risalita partita prima consegna la sua risposta a chi la
  aspetta, ma non la registra. Le risposte sono al più 4 096; alla successiva
  si ricomincia da zero.
- *Chi tiene qualcosa calcolato dalle risposte vede quando dimenticare.*
  `locate-dominating-file-generation` restituisce `generation`: finché il
  numero è lo stesso, ogni risposta ricordata è ancora quella. Il modulo dei
  progetti lo tiene accanto alla radice di ogni buffer (@mod-project), e
  ricalcola le radici solo quando si è dimenticato qualcosa.

+ *Una risalita su un'altra macchina è una domanda sola.* Chiedere a un host
  remoto ogni nome in ogni directory costa un giro per domanda: sei livelli e
  tre nomi fanno diciotto giri. `Locate` porta all'agente la domanda intera,
  e la risposta torna in un giro. La memoria e l'attesa restano quelle di
  qui: la chiave è la partenza con il prefisso, e un host lento risponde
  `timeout` e registra più tardi, come un disco lento; finché la connessione
  non ha salutato, la risalita non chiede nulla e risponde `timeout` subito.
  Costa la stessa risalita scritta due volte, qui e nell'agente
  (`agent/ops.rs`). Scartato: `Host::holds` remoto per ogni directory, ciò
  che c'era.

=== L'indice dei file <indice-file>

`file-index` risponde con i file che stanno sotto una directory, come percorsi
relativi, senza aspettare il disco: ciò che sa finora, e a che punto è. Lo
stato è in `FileIndex` (`editor/file_index.rs`), un campo di `EditorState` con
un `Mutex` suo, come `Locate`. La visita che legge il disco, `walk`, sta in
`host/local.rs` con le `Rules` e `Walked`, il modo in cui è finita, e il thread
la chiede a `Host::index` dell'host della radice (@smistamento); la sintassi
dei pattern è in `host/ignore.rs`. Nessuna delle due sa nulla dell'editor. Su
un'altra macchina `Host::index` manda `Index` con le stesse `Rules`: la visita
la fa l'agente, alla velocità del disco di là, e i suoi blocchi arrivano come
`Part` e vanno a `show` come quelli di qui, sicché la lista cresce mentre si
visita.

Un indice vale per una coppia: la directory, già assoluta, e le `Rules` ---
`exclude`, righe nella sintassi di un `.gitignore` che valgono dalla radice;
`ignore_files`, i nomi dei file le cui righe valgono nella loro directory e
sotto; `limit`. La stessa directory con altre regole è un altro indice. Il
nucleo non sa che cosa sia un repository: `.gitignore` è un nome che il
chiamante passa, e `dired-find-recursive` lo passa (@mod-dired).

`walk` percorre l'albero in ampiezza, ogni directory in ordine di nome, e prima
di leggerne una chiede `keep_going`. Letta una directory, ne legge i file di
esclusione e, se ne ha, apre uno `Scope` --- la directory, i suoi pattern, lo
scope di sopra --- che vale per ciò che contiene. Un percorso lo decide lo
scope più vicino che lo nomina, e dentro lo scope l'ultima riga che lo nomina:
l'ordine di git, in cui le righe date stanno sotto ogni file di esclusione,
come un `core.excludesFile`. Una directory esclusa non si legge, e un `!` non
riporta ciò che contiene. I collegamenti simbolici si elencano senza
seguirli. Ogni 512 file o 20 ms la visita passa a `show` ciò che ha trovato da
allora; alla fine ordina tutto.

#canvas(height: 5.6cm)[
  #node(2.2cm, 0.8cm, 3.6cm, 0.9cm, [`file_index(radice, regole)`], fill: accent.lighten(85%))
  #node(7.4cm, 0.8cm, 3.6cm, 0.9cm, [visita dovuta? \ al più `WALKS` fuori])
  #node(13.4cm, 0.8cm, 4.6cm, 0.9cm, [copia di `paths` e stato: subito], fill: paper)
  #node(7.4cm, 2.8cm, 3.6cm, 1.1cm, [thread `file-index` \ (`spawn_work`)])
  #node(13.4cm, 2.8cm, 4.6cm, 1.1cm, [prima visita: ogni blocco \ si aggiunge a `paths`], fill: paper)
  #node(7.4cm, 4.7cm, 3.6cm, 0.9cm, [`walk` finita])
  #node(13.4cm, 4.7cm, 4.6cm, 0.9cm, [la lista ordinata sostituisce \ `paths`, se il numero è lo stesso], fill: paper)

  #carrow((4.0cm, 0.8cm), (5.6cm, 0.8cm))
  #carrow((9.2cm, 0.8cm), (11.1cm, 0.8cm))
  #carrow((7.4cm, 1.25cm), (7.4cm, 2.25cm), label: [sì], dx: 10pt)
  #carrow((9.2cm, 2.8cm), (11.1cm, 2.8cm), label: [`show`], dy: -8pt)
  #carrow((7.4cm, 3.35cm), (7.4cm, 4.25cm))
  #carrow((9.2cm, 4.7cm), (11.1cm, 4.7cm))
]

- *Chi chiede non aspetta.* `EditorState::file_index` prende il lock, copia la
  lista e lo stato e lo rilascia: i percorsi sono `Arc<str>`, e la copia costa
  un contatore per percorso. Una visita dovuta parte dopo, su un thread
  dedicato (@thread-dedicati). Il lock non si tiene mai attraverso il disco, e
  la primitiva paga un'unità di carburante per ogni percorso che consegna.
- *L'indice cresce mentre si visita.* La prima visita aggiunge a `paths` i
  blocchi che `show` riceve, e dice al front-end di ridisegnare
  (`changed_in_background`). Finché è fuori lo stato è `walking` e l'ordine è
  quello della visita; quando finisce, la lista ordinata prende il suo posto,
  con lo stato `complete`, o `truncated` se si è fermata al limite.
- *Una visita di nuovo non si vede.* Alla domanda su un indice la cui visita è
  cominciata da `file-index-max-age` secondi o più, 10 se l'impostazione non
  dice altro, parte un'altra visita; fino alla sua fine la risposta è la lista
  vecchia, e la nuova la sostituisce in un passo. nil non rivisita mai, 0 a
  ogni domanda con nessuna visita fuori.
- *I numeri sono limitati.* Al più `INDEXES` indici, otto: uno in più toglie
  quello chiesto meno di recente. Al più `WALKS` visite fuori, quattro: un
  indice che ne vorrebbe un'altra la riavrà alla domanda dopo, così un disco
  appeso tiene quattro thread, per quante volte lo si interroghi.
- *Una visita sa se serve ancora.* Porta un numero e un `wanted`, che
  `file-index-forget` e l'uscita dalla cache abbassano: la visita esce alla
  directory seguente, e una visita che non è più quella del suo indice non
  registra nulla. Una fermata con `stop-worker` lascia l'indice senza visita,
  e la domanda dopo ne avvia un'altra.
- *Una radice che non si legge* dà un indice completo e vuoto, e una riga nel
  log.

=== Le segnalazioni <segnalazioni>

Un produttore --- una build, un linter, un correttore --- dice cose su un tratto
di un file: un intervallo, una gravità, un messaggio, un codice. Il deposito le
tiene tutte, per file e per produttore, e risponde per file, per produttore e
per prefisso di directory. Non sa chi siano i produttori né che cosa ne faccia
chi chiede: un produttore è un nome, un file un percorso assoluto, e il
deposito non disegna nulla. Il compartimento è `Findings`
(`managers/findings.rs`), la sua metà della facciata `editor/findings.rs`, le
primitive `primitives/findings.rs`.

#ref-table(
  columns: (3.4cm, 1fr),
  header: ([Struttura], [Contenuto]),
  [`Finding`], [`start` e `end`, riga da 1 e colonna da 0, come il produttore li ha detti; `severity`, uno fra `Error`, `Warning`, `Info`, `Hint`; `message`; `code`, facoltativo, come testo; `unit`, ciò che contano le colonne, un `Unit` di @posizioni-unita.],
  [`Set`], [Le segnalazioni di un produttore per un file, nell'ordine dato; `generation`, il numero della sostituzione che le ha fatte; `placed`, i marcatori, quando il file è aperto; `edited`, se il buffer è stato chiuso dopo una modifica.],
  [`Placed`], [Una coppia di marcatori, inizio e fine, per segnalazione, e la `version` del buffer quando sono stati fatti.],
  [`Findings`], [`by_file`, un `BTreeMap` dal file a un `BTreeMap` dal produttore al suo `Set`; `by_producer`, i file di ogni produttore; il prossimo numero di generazione.],
)

`Findings` garantisce che una coppia (produttore, file) abbia al più un `Set` e
che una sostituzione lo cambi in un passo: chi chiede vede le segnalazioni di
prima o quelle di dopo, mai un misto. Le tre domande leggono la stessa tabella.
Per file è una chiave; per produttore, i file di `by_producer`; per directory,
un intervallo di `by_file` che comincia alla directory seguita da un
separatore, e finisce alla prima chiave che non comincia così: `/a/b` tiene
`/a/b/c`, non `/a/bc`. Il percorso lo rende assoluto la primitiva, con
`expand_path`, prima che entri.

Le posizioni sono quelle del produttore, e, quando il file è aperto, una coppia
di marcatori per segnalazione nella tabella `Markers` del buffer che lo visita
--- la stessa delle liste di risultati (@risultati) ---, che le tre porte
spostano con il testo. Una domanda risponde con il posto dei marcatori quando
ci sono tutti, e con quello del produttore altrimenti, e con `:stale` vero
quando la `version` del buffer non è più quella in cui i marcatori sono stati
fatti: il testo è cambiato da quando il produttore ha parlato. Una sostituzione
nuova fa marcatori nuovi, e la segnalazione torna fresca. Le colonne restano
nell'unità del produttore e si convertono dove c'è il testo, con
`positions::position`: quando si fanno i marcatori (`make_markers`) e quando lo
schermo disegna una segnalazione che non li ha. Il posto letto dai marcatori,
invece, ha le colonne in caratteri, e la risposta lo dice con `:unit`
`char`. I marcatori si fanno
in due momenti: quando arriva una sostituzione e un buffer visita il file, e
quando il file si apre (`new_buffer`, `new_file_buffer`, con `place_findings`
prima degli hook). Quando il buffer si chiude, `unplace_findings` dimentica i
marcatori, che se ne vanno con lui, e annota in `edited` se il testo era
cambiato: la segnalazione torna al posto del produttore e resta vecchia. Il
buffer che visita un file si cerca per percorso a ogni domanda, non si ricorda
per nome: gli id dei marcatori sono unici in tutto l'editor, e un buffer
rinominato, o chiuso e riaperto, non ha quelli di un altro.

`findings` è una foglia dell'ordine dei lock (@ordine-lock): si prende da solo,
e non lo si tiene mai insieme a un altro lock. Una sostituzione passa per tre
acquisizioni, una dopo l'altra.

#canvas(height: 5.2cm)[
  #node(2.2cm, 0.8cm, 3.6cm, 0.9cm, [`finding-set`], fill: accent.lighten(85%))
  #node(8.4cm, 0.8cm, 5.6cm, 0.9cm, [`findings_mut`: sostituisce, \ nuova generazione `g`, marcatori vecchi])
  #node(14.8cm, 0.8cm, 3.6cm, 0.9cm, [nessun buffer visita \ il file: fine], fill: paper)
  #node(8.4cm, 2.5cm, 5.6cm, 0.9cm, [`with_buffer_mut`, da solo: toglie \ i marcatori vecchi, fa i nuovi])
  #node(8.4cm, 4.2cm, 5.6cm, 0.9cm, [`findings_mut`: `place(g)`])
  #node(14.8cm, 3.7cm, 3.6cm, 0.7cm, [`g` è ancora quella: \ registrati], fill: paper)
  #node(14.8cm, 4.7cm, 3.6cm, 0.7cm, [altrimenti: tolti \ dal buffer], fill: paper)
  #carrow((4.0cm, 0.8cm), (5.6cm, 0.8cm))
  #carrow((11.2cm, 0.8cm), (13.0cm, 0.8cm))
  #carrow((8.4cm, 1.25cm), (8.4cm, 2.05cm))
  #carrow((8.4cm, 2.95cm), (8.4cm, 3.75cm))
  #carrow((11.2cm, 4.0cm), (13.0cm, 3.7cm))
  #carrow((11.2cm, 4.4cm), (13.0cm, 4.7cm))
  #note(0.2cm, 3.0cm)[tra un'acquisizione e l'altra \ può arrivare un'altra \ sostituzione: la generazione \ la riconosce]
]

Aprire un file fa lo stesso a rovescio: copia fuori i `Set` del file, fa i
marcatori sotto il lock del buffer, e registra ognuno se la sua generazione è
ancora quella; i rifiutati si tolgono. Una domanda copia fuori i `Set`, li
rilascia, e legge i marcatori sotto il lock del buffer, uno alla volta.

Le primitive sono `finding-set`, `finding-clear`, `findings-for-file`,
`findings-of-producer` e `findings-under`; una segnalazione, in entrata e in
uscita, è una lista di proprietà. Un elenco con una voce sbagliata si rifiuta
intero, prima di toccare il deposito. L'uso è nella pagina `findings`. Ciò che
lo schermo ne mostra è in @segnalazioni-schermo.

=== L'ambiente <ambiente>

`setenv` non cambia l'ambiente del processo: scrive in una tabella
dell'editor (`EditorState::environment`) un valore, o che la variabile è
tolta. `getenv` legge prima la tabella e poi il processo, e ogni programma
avviato riceve la tabella sopra l'ambiente del processo (`apply_environment`
ne dà l'elenco, che `host::local::spawn` applica con `Command::env` ed
`env_remove`). Cambiare l'ambiente del processo era
`unsafe`: il lock di `std` mette in fila le sue letture e l'avvio dei processi,
non il codice C che legge l'ambiente da sé, come le librerie di sistema della
finestra grafica su un thread loro. `setenv` rifiuta un nome vuoto, o con `=`
o un byte nullo, con cui nessun programma partirebbe più. La tabella è di un
editor: `~` si espande con la `HOME` del processo, che `setenv` non tocca.
`data-directory` cerca la directory dei dati accanto
all'eseguibile, e un livello sopra, dove la trovano i binari dei test.

=== Uscire <uscire>

`quit` offre di salvare, uno alla volta, i buffer per cui `has_unsaved_work`
risponde sì: modificati, scrivibili e con un file. Poi tre passi, ognuno dei
quali chiama il successivo, subito o dalla risposta a una domanda:
`quit--confirm` chiede di scrivere `yes` se qualcosa è ancora da salvare;
`quit--processes`, se `confirm-kill-processes` non è `nil`, chiede di scrivere
`yes` per i processi ancora vivi che `running_to_ask_about` elenca, i
dialoganti e i comandi di shell avviati senza `:query nil` (il modulo `lsp`
avvia così i suoi server); `quit--query` esegue `kill-editor-query-functions`
fino al primo `nil` (@hook) ed esce se nessuna funzione rifiuta. I comandi di
shell da nominare li tiene `shell_commands_asked`, per nome dell'uscita,
accanto al contatore di `shell-command-running-p`: entrano con
`begin_shell_command` e escono con `finish_shell_command`, dal thread del
comando. `quit-without-saving` salta tutto. `save-some-buffers`
fa le stesse domande e alla fine chiama AFTER. Ogni domanda è una keymap
transitoria con quattro tasti, `y`, `n`, `!` e `q`, che chiamano
`save-some-buffers--answer` con il resto della lista; prima di ogni domanda il
buffer viene guardato di nuovo, perché una risposta esegue del Lisp che può
averlo salvato o chiuso. Salva `write_buffer`, in `files.rs`. `close-buffer`
chiede con la stessa funzione. Uscire ferma soltanto il ciclo del front-end:
la sessione la scrive `main.rs`, dopo (@memoria).

Poi `main.rs` chiama `EditorState::exit`, che esegue `kill-editor-hook` prima
di `shutdown`: lo stop dei lavori manda `TERM` ai processi e chiude il thread
che ne scrive l'input, quindi ciò che l'hook vuole dire a un processo va detto
prima. L'hook ha le sole funzioni globali e, con l'attesa che segue,
`EXIT_HOOK_LIMIT` (un secondo). Il tempo si guarda tra una funzione e
l'altra: il Lisp non si interrompe, e una funzione lenta la ferma soltanto il
suo carburante; quelle rimaste al limite non girano, e il log le nomina.
Dopo l'hook `wait_for_finishing` aspetta, nel tempo che resta, i processi
dialoganti con l'input chiuso, cioè quelli a cui l'hook ha detto di finire;
gli altri, un comando di shell per esempio, non trattengono l'uscita. Poi
`shutdown` procede come sempre, e `kill_left_over` uccide ciò che resta
(@processi-figli). In un panic `main.rs` chiama soltanto `shutdown`: l'hook
eseguirebbe Lisp su uno stato forse lasciato a metà. Il modulo `lsp` manda da
qui `shutdown` ed `exit` ai server pronti, senza aspettarne la risposta, e ne
chiude l'input.

=== Le domande <domande>

Una domanda non restituisce la risposta: la primitiva mette la domanda sullo
schermo e torna, e la risposta arriva dopo, con un altro tasto, come chiamata
della callback che le è stata data. `y-or-n` installa una keymap transitoria in
cui rispondono solo `y` e `n` (`OnUnbound::Refuse`: un altro tasto non fa nulla
e non dice nulla); ogni tasto chiama `ask--answer`, che toglie la keymap prima
di chiamare la callback. `yes-or-no` apre il minibuffer e passa ciò che viene
scritto a `ask--typed`, che chiede di nuovo se non è né `yes` né `no`;
chiudere la domanda vale `no`. `ask_with_keys` è la stessa cosa con i tasti
scelti da chi chiama: la usa `save-some-buffers`.

=== I buffer <primitive-buffer>

`buffers.rs` crea, cambia, legge e chiude i buffer. `kill-buffer` è il comando,
e `close-buffer` la stessa funzione sotto un altro nome: un buffer con lavoro da
salvare chiede prima, con `yes-or-no`, e la risposta lo chiude con
`kill-buffer-without-saving`. `buffer-put` e `buffer-get` appendono a un buffer
un valore Lisp, nella tabella dei dati del buffer, sotto il nome `lisp:CHIAVE`.
`major-mode`, `buffer-modified-p`, `buffer-modified-tick` e `buffer-file-name`
leggono il nome del buffer allo stesso modo, quello corrente se manca.
`buffer-modified-tick` dà `Buffer::version`, il numero che le porte, l'undo e
`adopt_text` incrementano (@due-porte), come numero Lisp: un `f64` tiene esatti
gli interi fino a 2#super[53]. Salvare e `set-buffer-modified-p` toccano
`is_modified`, non la versione.

=== Le finestre <primitive-finestre>

`windows.rs` divide e chiude le finestre (`split-window-below`,
`split-window-right`, `delete-window`, `delete-other-windows`,
`display-buffer-at-bottom` per una striscia in fondo alla cornice), sposta il
focus (`other-window`, `select-window`), scorre la vista (`scroll-up-command`,
`scroll-down-command`, `recenter`) e apre e chiude le flottanti
(`make-floating-window`, `close-floating-window`). Con una misura, una
divisione fissa le righe o le colonne della finestra divisa (`FirstFixed`), e
la nuova prende il resto. `close-floating-window` chiude sempre la flottante
più recente, e senza flottanti non fa nulla. `Windows::set_focused` rifiuta
una finestra che non c'è, che può essere quella da cui una flottante è stata
aperta e che è stata chiusa nel frattempo; se non c'è più nemmeno quella che
aveva il focus, il focus va alla prima finestra affiancata.

`window-list` dà gli id delle finestre affiancate della tab, senza i prompt
(`Windows::tiled_ids`); `window-buffer` ciò che una di esse mostra, la
focalizzata senza argomento; `window-history` la storia di una finestra,
`Window::history` (`Windows::history_of`), letta finora solo da
`close_buffer`. Una finestra nata da una divisione ne eredita la storia,
perché la divisione copia la finestra. `previous-buffer` e `next-buffer`, in
`buffer-list.lisp` (@mod-buffer-list), e la tab di un progetto
(@mod-project) la leggono.

`recenter` senza un posto fa il giro: il centro, e poi, se il comando
precedente era ancora `recenter` (`last_command_is`), l'alto, il basso e di
nuovo il centro. A che punto è lo tiene `Runtime::next_recenter`, che un
comando diverso fa ripartire dal centro. Con un posto dato non c'è giro, e
due `(recenter)` nello stesso comando Lisp centrano due volte: il giro è dei
tasti, non della funzione.

=== Gli argomenti <lettori-argomenti>

`args.rs` ha i lettori con cui le primitive leggono i loro argomenti: `text`,
una stringa; `name`, un simbolo o una stringa, nil compreso, che diventa il nome
`nil`, per un nome che non può mancare; `name_or_empty`, `name_or` e
`optional_name`, con il valore che danno quando l'argomento manca, e per cui
nil è un argomento che manca: è così che un modulo passa avanti un argomento
facoltativo che non ha ricevuto. Le primitive delle liste di risultati leggono
BUFFER allo stesso modo, con `named_buffer`;
`movement_count` e `repeat_count`, i conteggi (@primitive-modifica); `width`,
una larghezza o una colonna, che oltre `WIDTH_LIMIT`, un milione di caratteri,
dà l'errore di Emacs `(args-out-of-range N)`, con `out_of_range`: una stringa
così lunga si chiede al sistema, e un'allocazione che rifiuta chiude il processo
invece di fallire. La usano `indent-line-to` e `kmacro-insert-counter`; `list`,
gli elementi di una lista in tutte e due le forme in cui arriva, una catena di
cons o la `Form` di una lista che una macro cita dai suoi argomenti; `quoted`,
che mette un valore in una forma da valutare dopo, come le callback delle
domande.

== Comandi, ricerche e modi <primitive-comandi>

Le ultime primitive stanno anch'esse in un file per concetto. Quasi tutte danno
a Lisp un meccanismo che il manuale descrive nel suo capitolo, e la tabella vi
rimanda; le sezioni che seguono dicono ciò che non è scritto altrove.

#ref-table(
  columns: (3.9cm, 1fr),
  header: ([File], [Contenuto]),
  [`mod.rs`], [La macro `primitive!`, `Registry` e `install_primitives` (@primitive).],
  [`commands.rs`], [Il registro dei comandi, `call-interactively`, la catena dei prompt che raccoglie gli argomenti e `M-x` (@comandi).],
  [`keymaps.rs`], [`define-key`, `set-local-keymap`, le keymap transitorie, i tasti di ripetizione e `repeat` (@keymap).],
  [`help.rs`], [Ciò che si può chiedere all'editor di sé, per le pagine dell'aiuto (@aiuto).],
  [`minibuffer.rs`], [Il prompt, le sue risposte, il completamento con Tab e la storia (@minibuffer).],
  [`completion.rs`], [Il completamento nel buffer: le fonti e chi le interroga (@completamento).],
  [`fuzzy.rs`], [`fuzzy-filter`, la corrispondenza approssimata (@completamento).],
  [`isearch.rs`], [La ricerca incrementale (@ricerca-incrementale).],
  [`replace.rs`], [La sostituzione, i suoi verbi e la vista predefinita (@sostituzione); `replace-regions`, una lista di sostituzioni in un passo (@modifiche-multiple).],
  [`occur.rs`], [Le ricerche di occur e di grep, che producono una lista (@ricerche).],
  [`results.rs`], [Le liste di posti: leggerle, percorrerle con `next-error`, attaccarne una da Lisp, mostrarle (@risultati).],
  [`modes.rs`], [`make-mode`, gli hook, `add-auto-mode`, i modi minori e le loro regole (@modi, @modi-minori).],
  [`grammar.rs`], [Le regole e le regioni della grammatica (@lessici).],
  [`syntax_table.rs`], [La tabella sintattica e le domande allo scanner: `syntax-ppss`, `balance-point`, `bounds-of-enclosing-list` (@lessici).],
  [`theme.rs`], [Le facce e i loro stili (@facce).],
  [`overlays.rs`, `virtual_text.rs`, `markers.rs`], [Overlay, testo virtuale e marcatori (@mark-overlay).],
  [`folds.rs`], [I fold e i blocchi da piegare (@fold).],
  [`evaluation.rs`, `diagnostics.rs`], [Valutare un file o un testo, e riferire: il log, il backtrace, l'area dei messaggi (@valutazione).],
  [`loading.rs`], [Caricare un modulo una volta, e ciò che si sa di quelli caricati e dei plugin (@moduli-lisp).],
)

=== Il completamento <completamento>

Una #emph[fonte] di completamento è una funzione senza argomenti, chiamata con
il suo buffer corrente e il punto dove l'utente l'ha lasciato. Risponde nil, «non
è mio», o `(START END CANDIDATES)`: le posizioni del testo che si offre di
sostituire e i candidati, stringhe o coppie `(VALUE . DESCRIPTION)`, la forma
che `*completion-read-function*` mostra già.

`completion-at-point` chiede alle fonti del modo del buffer, poi a quelle di
tutti i buffer (`add-completion-function`, `set-completion-functions`), a meno
che il modo non abbia detto, con `:global nil`, che le sue sono le sole:
`MajorMode::completion_global`, che `Modes::completion_sources` legge prima di
aggiungere le globali. Un `set-completion-functions` senza `:global` lascia il
valore com'era, perché rifare l'elenco non ridia al modo, senza volerlo, fonti
che aveva escluso. La prima
che risponde fissa il testo da completare, e quelle dopo che reclamano lo
stesso testo aggiungono i loro candidati; una che ne reclama un altro si salta.
Una risposta malformata costa quella fonte, e il log lo dice. I candidati si
confrontano con ciò che è scritto attraverso `*completion-filter-function*`, o
dall'inizio se è nil; due fonti che offrono lo stesso nome lo danno una volta,
con la descrizione della prima. Un candidato solo si mette al posto del testo;
più d'uno vanno al presentatore, `*completion-read-function*`, che chiama
`completion-at-point-choose` con quello scelto, e senza un presentatore si mette
quanto hanno in comune e se ne dice il numero.

Ciò che viene dopo le fonti è una funzione sola, `offer`, e
`completion-offer` la offre a chi ha i candidati più tardi, quando il comando
è finito: una fonte non può aspettare una risposta che arriva tra un comando e
l'altro. Le dà il testo e i candidati, e una funzione da chiamare con il
candidato messo, così come è stato offerto. Con un candidato solo la chiama
subito; con il presentatore la funzione e i candidati si aggiungono a
`*completion-at-point-region*`, e `completion-at-point-choose`, dopo aver
sostituito, cerca tra i candidati quello con il valore scelto e glielo passa.
Che il buffer e il punto siano ancora quelli lo controlla chi chiama.

Il presentatore può scegliere qualche tasto dopo, quando il comando che ha
offerto è finito. Ciò che la scelta sostituisce sta quindi alla radice
dell'ambiente, in `*completion-at-point-region*`, come
`(START END LENGTH BUFFER)`, con la lunghezza del buffer al momento dell'offerta:
ciò che si scrive nel frattempo dentro la parola, e che restringe la striscia,
sposta la fine della differenza. BUFFER è il buffer dell'offerta, di cui sono le
posizioni: una scelta che arriva con un altro buffer corrente non si mette da
nessuna parte, e l'offerta resta valida nel suo.
`*completion-at-point-start*` dice dove comincia il testo solo mentre il
presentatore riceve i candidati, ed è come distingue un completamento in un
buffer da uno in un prompt. `buffer-words` e `bounds-of-thing-at-point` sono i
pezzi con cui sono fatte le fonti di `completion-at-point.lisp`, con una regola
sola per che cosa sia un simbolo: lettere, cifre, `_`, `-` e `*`.

`fuzzy-filter` tiene i candidati in cui i caratteri del modello compaiono in
ordine, anche separati, ignorando le maiuscole, e li ordina per punteggio. Ogni
carattere vale uno, nove in più all'inizio di una parola (all'inizio, dopo
`-`, `_`, `/`, `.`, uno spazio, `:` o `\`, o una maiuscola dopo una minuscola),
otto in più accanto al precedente; il modello intero nel candidato vale quindici,
venticinque all'inizio; la lunghezza toglie un quarto di sé. A pari punteggio
resta l'ordine d'arrivo. Il modulo `completion.lisp` lo lega a
`*completion-filter-function*`.

=== L'aiuto <aiuto>

`help.rs` dà le risposte di cui sono fatte le pagine dell'aiuto: `key-binding`,
ciò che una sequenza esegue e la keymap che glielo dà (`transient`, `local`,
`mode`, `global`), `keys-with-prefix`, `keymap-bindings`, `where-is`,
`command-specs`, `help--macro-doc` e `read-key-sequence`, che arma la cattura
(@cattura). Le pagine, `describe-key` e le altre, sono `help.lisp`. Ogni
risposta passa dalla risoluzione dell'editor, attraverso la facciata, ed è ciò
che premere i tasti farebbe. Il TARGET di un legame si dà come dati, non come
la sintassi che la keymap conserva: una `Form` non è una lista per `car`, e il
comando dentro non si raggiungerebbe.

=== Le ricerche nei buffer e nei file <ricerche>

`occur--scan` cerca nel buffer corrente, subito, sul thread dei comandi, con
`Pattern::scan`, e paga un'unità di carburante per carattere. `grep--scan`
cerca nei file sotto una directory su un thread dedicato (@comandi-shell), che
scrive nella lista man mano che trova. Tutte e due prendono il buffer della lista
con `prepare_results_buffer` (@risultati), vi scrivono un'intestazione, il
modello e dove si è cercato, gli attaccano un `Results` e lo rendono di sola
lettura. Alla fine la lista è segnata come completa e riceve una riga di chiusura,
`--- N matches ---`, che dice anche se la ricerca si è fermata prima.

La ricerca nei file non entra nelle directory di `PRUNE`, le stesse che salta
`find-file-recursive` (`.git`, `target`, `node_modules` e simili), si ferma a
20 000 file e a 10 000 corrispondenze. Su questa macchina chiede la visita e il
testo dei file a `Host::walk_files` e `Host::file_text` (@smistamento). Su
un'altra `TreeSearch::run_there` manda un `Grep` (`host::grep`): l'agente
visita e legge come qui, con lo stesso `Pattern` e lo stesso `looks_binary`,
e sulla rete passano solo le righe trovate, con il file relativo alla radice
e la posizione, scritte nella lista man mano che arrivano. Il modello viaggia
come testo, con `regexp` e `case-fold-search`, e l'agente lo compila di
nuovo; la stessa ricerca dà le stesse righe di qua e di là. Legge ogni file
nella sua codifica, come
`find-file` (@codifiche), così una corrispondenza in un file Windows-1252 si
trova e si apre dove è; salta senza dirlo un file che non si legge e uno
binario, quello che `looks_binary` riconosce da un byte nullo tra i primi 8000,
come fa Git: in Windows-1252 ogni byte si decodifica, e decodificare non dice
più che cosa è testo. Un file aperto in un buffer con modifiche si cerca nel testo del buffer;
su un'altra macchina, com'è sul disco di là.
La fermano `stop-worker` con il nome della lista e la chiusura della lista; ciò
che è stato trovato resta. Occur e grep sono due produttori, ma le loro liste
sono dello stesso modo, e si mostrano nella stessa striscia.

+ *Una ricerca remota va dove sono i file.* Leggere ogni file attraverso la
  connessione per cercarlo qui porterebbe sulla rete un albero intero per
  trovare dieci righe. `Grep` cerca sulla macchina dei file e porta indietro
  solo ciò che ha trovato. Costa il modello compilato due volte, e le
  modifiche non salvate di un buffer remoto, che l'agente non vede. Scartato:
  `Host::walk_files` e `Host::file_text` remoti, un giro per file, ciò che
  c'era.

=== Valutare e riferire <valutazione>

`eval-file` e `eval-string-top-level` valutano alla radice dell'ambiente, come
`init.lisp` (@avvio): ciò che il testo definisce resta, da qualunque funzione
siano chiamate. `eval-string-top-level` risponde `(t VALUE)` o `(nil WHY)`, e
toglie dalla pila delle chiamate le voci che un errore vi ha lasciato; è ciò che
`M-:` usa, in `minibuffer.lisp`.

`log` aggiunge una riga al log senza mostrarla, `all-logs` lo restituisce,
`backtrace` dà la pila delle chiamate dell'ultimo errore, senza la propria
voce, e `set-echo-message` scrive nell'area dei messaggi; `message`, in
`debug.lisp`, fa le due cose insieme. La pagina `diagnostics` del manuale
dell'utente li descrive.

== Le decisioni <decisioni-primitive>

+ *Un file per concetto.* Le primitive di modifica stanno in tredici file, e
  ognuno ha il nome di ciò che contiene: `kill-word` si trova in `killing.rs`,
  accanto a `yank` e a `cut_out`, e `indent-line-to` in `indentation.rs`, il
  nome della pagina che lo descrive.
+ *Le porte prendono il `Buffer` intero, e il loro risultato non si ignora.*
  Registrare una modifica richiede la storia che sta accanto al testo, e
  prenderli insieme rende impossibile tenere l'uno senza l'altra. Il `bool` è
  `#[must_use]`: un chiamante non può supporre in silenzio che la modifica sia
  avvenuta e dire all'utente che è andata.
+ *Un messaggio solo per il rifiuto.* «Buffer is read-only», lo stesso per ogni
  primitiva: il motivo è sempre quello, e il nome del comando non direbbe
  nulla che l'utente non sappia, perché ha premuto il tasto. Il silenzio è ciò
  da evitare: un tasto che non fa nulla e non dice nulla sembra un editor
  rotto, non un buffer protetto. Per questo il rifiuto si dice anche alla fine
  del comando, per quelli che non lo dicono da sé.
+ *Una modifica disattiva il mark, non lo cancella.* Ogni modifica passa dalle
  porte, quindi una modifica chiude la selezione, come in Emacs. La posizione
  resta per `exchange-point-and-mark`, e un mark attivo non ha mai avuto una
  modifica sotto: non va mai spostato.
+ *`changed` è una funzione sola.* Le tre porte passano dalla stessa funzione
  per versione,
  colorazione, punti di ripresa ed evento `buffer-changed`. Una modifica che
  incrementasse la versione senza invalidare la colorazione, o il contrario, si
  vedrebbe solo sullo schermo, minuti dopo, come un colore che non si assesta.
+ *`insert` unisce i suoi argomenti.* `(insert a b c)` è una modifica sola: un
  passo di undo, e un cambiamento solo per l'evidenziatore.
+ *L'incolla normalizza i fine riga, `insert` no.* Un terminale in modalità
  bracketed paste consegna i byte della selezione, e un a capo arriva spesso
  come CR, ciò che manda Invio; l'indice delle righe conta solo `\n`, e dieci
  righe incollate sarebbero una riga lunga con nove caratteri invisibili. La
  conversione sta alla porta da cui passa ogni incolla, anche uno yank dagli
  appunti di sistema; un CR scritto da Lisp di proposito resta un CR. La
  conversione è la stessa su ogni sistema: gli appunti di Windows danno CRLF, e
  l'indice delle righe conta solo `\n` anche lì.
+ *Una kill restituisce il testo, e l'anello lo riceve dopo.* L'anello è un
  compartimento che non si prende mai con il lock di un buffer: prenderlo nella
  closure aggiungerebbe all'ordine dei lock un arco che nient'altro rispetta.
  Per questo `cut_out` restituisce il testo e ogni kill lo consegna fuori.
+ *Una kill rifiutata non mette nulla nell'anello.* Un testo nell'anello che è
  ancora nel buffer verrebbe duplicato dallo yank seguente. Lo stesso per
  `yank`: un'incollatura rifiutata non registra una posizione, che il
  `yank-pop` seguente userebbe per cancellare altro testo.
+ *I nomi e la distinzione sono quelli di Emacs.* `kill-*` mette nell'anello
  ciò che toglie, `delete-*` lo scarta: una configurazione scritta per Emacs
  trova i comandi che si aspetta, e si comportano come lì.
+ *Una cancellazione toglie ciò che il movimento attraversa.* Una kill non
  calcola da sé dove arriva: chiede alla funzione del movimento con lo stesso
  nome. Due calcoli separati finirebbero per divergere, e la differenza si
  vedrebbe solo come «a volte si mangia il trattino basso».
+ *La colonna obiettivo sopravvive a una serie di movimenti verticali.* Riletta
  dal punto a ogni movimento, una riga corta in mezzo la ridurrebbe per sempre:
  si scende oltre una riga corta, si risale, e non si torna dove si era. Si
  rilegge quando il comando precedente non era un movimento verticale
  (`last-command`), e si chiede prima del lock del buffer.
+ *Il punto come numero: funzioni, non comandi, in caratteri.* Nessuno arriva
  utilmente a `point` con `M-x`, mentre ogni movimento descritto è un comando.
  Una posizione fuori dal buffer va al bordo più vicino invece di essere
  rifiutata: è quasi sempre una posizione calcolata prima di una modifica, e
  mettere il punto in un posto vero serve più di un errore.
+ *Le espressioni si lessicano, le parole no.* Da fuori `forward-word` e
  `forward-sexp` si somigliano; dentro, una parola si trova guardando i
  caratteri, un'espressione lessicando il buffer con la tabella del modo, perché
  una parentesi è un delimitatore solo fuori da stringhe e commenti.
+ *L'indentazione: il meccanismo in Rust, la politica in Lisp.* La colonna di
  una riga è una domanda sulla lingua, e un modo nuovo deve poterla rispondere
  senza ricompilare; leggere e riscrivere l'indentazione attraverso le porte è
  meccanismo, e sta qui.
+ *Una riga vuota è indentata fino in fondo, e il punto tiene il suo
  carattere.* Così riporta Emacs, e così `indent-line-to` non conserva gli
  spazi in coda come testo. Il punto dentro l'indentazione va alla fine di
  quella nuova; oltre, tiene il carattere su cui stava, spostato della
  differenza.
+ *I verbi sono primitive.* Sono ciò che un editor #emph[è], come `kill-line`:
  un utente che toglie un file `.lisp` dalla sua configurazione non deve
  trovare `M-u` senza effetto.
+ *Ogni verbo dice dove lascia il punto.* È metà di ciò che rende un tasto
  ripetibile: `M-u M-u M-u` sale di tre parole perché ognuno lascia il punto
  dopo la parola che ha cambiato. I verbi degli spazi lo lasciano dov'erano gli
  spazi, così si continua a scrivere da lì.
+ *Una sostituzione che non cambia nulla non è una modifica.* Quando il testo è
  già quello che diventerebbe, `replace_span` sposta solo il punto. Non è
  un'ottimizzazione: una modifica che non cambia caratteri segnerebbe comunque
  il buffer come modificato, aggiungerebbe un passo di undo e sveglierebbe la
  colorazione, e mettere in maiuscolo ciò che lo è già lascerebbe un file da
  salvare.
+ *Senza regione, un errore.* Un comando che non fa nulla in silenzio quando
  l'utente credeva di avere una selezione è peggio di uno che lo dice; i
  rettangoli dicono lo stesso con le loro parole.
+ *`yank-pop` è un passo di undo.* Toglie e rimette attraverso le porte, nello
  stesso comando; il secondo passo non si tenta se il primo è stato rifiutato,
  che lascerebbe il testo nuovo in un buffer da cui quello vecchio non è uscito.
+ *Le modifiche si calcolano prima e si applicano dall'ultima.* Lavorare in
  avanti rende sbagliato ogni offset dopo la prima modifica, e lo sbaglio sembra
  plausibile: la prima riga viene giusta, la terza ha l'apertura in mezzo al
  testo. Ricalcolare a ogni passo funzionerebbe, con un lock e una lettura per
  riga. Il punto si rimette dallo stesso elenco.
+ *L'apertura va alla colonna della riga meno indentata.* Così un blocco
  commentato tiene la sua forma: aperture indentate con il codice fanno di un
  `if` annidato una scala di `//`. Le righe vuote dentro una regione restano
  vuote, perché un'apertura lascerebbe spazi in coda, e non contano per
  decidere se la regione è già commentata; una riga vuota da sola si commenta,
  perché è ciò che è stato chiesto.
+ *Una regione che finisce all'inizio di una riga non la prende.* Selezionare
  tre righe trascinando lungo il margine sinistro finisce sulla colonna 0 della
  quarta, che nessuno ha scelto. Vale per i commenti e per `Tab` su una
  regione.
+ *La grafia dei commenti la dice il modo.* Un commento è la sola sintassi che
  cambia con ogni lingua, e l'editor ne conosce già la grafia: niente qui decide
  come è fatto un commento, e un modo che non ha detto nulla lo sente dire,
  invece di ricevere un `#` o un `//` a caso.
+ *Il punto all'angolo in alto a sinistra.* È dove comincia il blocco appena
  toccato, da dove parte la prossima cosa da fargli, ed è la stessa risposta
  per tutti i comandi che cambiano il buffer. `copy-rectangle-as-kill` non lo
  sposta: il mark sopravvive a una copia, e il punto all'angolo andrebbe sopra
  il mark, lasciando una selezione senza larghezza; `M-w` fa lo stesso.
+ *Una riga corta si allunga per inserire, non per svuotare.* Una colonna che
  non esiste ancora è ciò che `open-rectangle`, `yank-rectangle` e
  `string-rectangle` devono riempire; `clear-rectangle` svuota ciò che c'è, e
  una riga corta non ha nulla da svuotare. Un blocco incollato arriva intero,
  con le righe che mancano in fondo al buffer, e senza spazi su una riga dove
  non porta nulla.
+ *`rectangle-mark-mode` spento torna una regione normale.* Premuto due volte,
  rende la selezione che c'era, non nessuna selezione; il flag sta sul mark, e
  non c'è una seconda cosa da ricordarsi di spegnere.
+ *I dati della corrispondenza hanno la forma di Emacs, in caratteri.* È la
  forma che ogni pezzo di Emacs Lisp si aspetta, e il codice portato funziona
  senza essere ristrutturato; il prezzo è `save-match-data`. Le posizioni sono
  caratteri, così una corrispondenza in una stringa con una `è` dà gli stessi
  numeri che in Emacs.
+ *I dati della corrispondenza sono per thread.* Un lavoro Lisp sul thread
  dell'esecutore e un comando sul thread principale non possono coordinarsi, e
  il primo non deve cambiare ciò che il secondo sta per leggere.
+ *Un'espressione sbagliata è un errore, non un nil.* Un'espressione che non
  compila è un difetto dell'espressione, e un nil la farebbe sembrare una
  stringa che non corrisponde. Una corrispondenza fallita invece lascia i dati
  com'erano.
+ *La forma di una voce è scritta una volta.* `scan-buffer` e le liste di
  risultati costruiscono le voci con le stesse funzioni, così una vista si
  scrive una volta e mostra risultati da ovunque. La lista è posizionale, come
  ogni risposta strutturata dell'editor; `KIND` distingue un buffer da un file,
  e `MATCH-START` e `MATCH-END` sono dentro `TEXT`, così una vista evidenzia
  senza cercare di nuovo.
+ *`scan-buffer` paga carburante per carattere percorso.* Un megabyte per
  un'unità permetterebbe a un ciclo un lavoro senza limite dentro un budget
  fatto per limitarlo; è la regola di `directory-files-recursive`, che paga
  un'unità per ogni percorso che restituisce.
+ *Un percorso è assoluto appena entra.* Un percorso relativo ha meno
  componenti di quanti sembri: l'elenco di `.` avrebbe l'intestazione `./`, e
  chiedere la directory sopra porterebbe alla radice, a un tasto da dove si era.
  Il rimedio non è insegnare a ogni chiamante a contare meglio: un percorso è
  ambiguo finché non è assoluto, e lo è solo nel momento in cui l'utente lo
  scrive.
+ *`..` si toglie per nome, senza chiedere al disco.* Attraverso un link
  simbolico le due risposte differiscono: per nome `/a/link/..` è `/a`, sul
  disco è il genitore della destinazione. Quella per nome è quella che vuole un
  elenco di file, dove `^` in `/a/link/` mostra `/a/`, da cui si veniva; ed è
  la sola possibile per un percorso che non esiste ancora, come la destinazione
  di una rinomina.
+ *I nomi dei file si compongono in Rust.* Che cosa sia un separatore e che
  cosa una radice lo dice la piattaforma: `/a/b` e `C:\a\b` hanno la stessa
  forma e nessun carattere in comune. Un modulo Lisp che spezza su `/` scrive la
  risposta di una piattaforma e la chiama regola.
+ *Un errore sul disco si riferisce, non si segnala.* Cancellare sei file non
  deve fermarsi al secondo perché uno è stato negato, lasciandone quattro e un
  elenco non aggiornato: chi chiama vuole sapere quali sono falliti, e
  continuare. Ogni primitiva risponde nil e scrive il motivo nel log, come
  `find-file` per un file che non legge.
+ *Le primitive del disco non chiedono, e non sono comandi.* Una conferma
  dipende dallo stato dell'editor, da una regione attiva, da un file aperto,
  dall'ultima risposta, e sta in Lisp con il resto dell'interfaccia; una
  primitiva che chiedesse non si potrebbe chiamare da uno script.
  `M-x delete-file` sarebbe un comando in cui solo il prompt separa un errore
  di battitura da un file cancellato: chi cancella usa il gestore di file
  (`dired.lisp`), che mostra che cosa c'è e chiede di conseguenza.
+ *La potatura sta in Rust, l'elenco arriva da Lisp.* Quali file interessino è
  politica, e sta in Lisp; non entrare in una directory è l'eccezione, perché
  non si può fare dopo: `.git` contiene migliaia di oggetti, e una visita che li
  raccogliesse spenderebbe il limite prima di arrivare a un file sorgente. Così
  anche i suffissi da scartare: filtrarli in Lisp costerebbe una valutazione per
  file e per suffisso.
+ *Una visita paga un'unità di carburante per percorso.* L'interprete conta
  un'unità per chiamata, giusto per un passo e sbagliato per una primitiva che
  restituisce una lista lunga quanto vuole: ventimila percorsi per tre unità. Il
  carburante deve limitare il tempo, e una visita che il contatore non vede fa
  un ciclo di visite che la guardia non ferma.
+ *Si chiede solo di un buffer modificato, scrivibile e con un file.* Un buffer
  senza un posto dove salvarlo non si salva rispondendo `no`: `*scratch*` e i
  buffer dell'aiuto e degli elenchi sono modificati di continuo, e chiedere di
  loro insegna a rispondere senza leggere. Uscire e chiudere un buffer usano la
  stessa funzione, così sono d'accordo su quali buffer contano.
+ *Due modi di chiedere.* Una risposta sbagliata non costa uguale ovunque: una
  domanda che sbagliando perde lavoro deve essere difficile da sbagliare
  (`yes-or-no`), e una fatta otto volte di fila non deve chiedere otto parole
  (`y-or-n`). Le domande di `save-some-buffers` sono tasti singoli; quella che
  perde il lavoro, alla fine di `quit`, si scrive per intero.
+ *Una domanda prende una callback.* L'editor non si blocca: un comando finisce
  e torna, e la risposta arriva dopo, in un altro comando, quando non c'è più
  nessuno a cui restituirla. In Lisp si legge come un `cond` diviso tra due
  lambda: è il prezzo di un editor che risponde mentre una domanda è sullo
  schermo.
+ *La callback sta nella forma, non in una variabile.* Ogni domanda costruisce
  la chiamata che le risponderà, `(ask--answer (quote CALLBACK))`, e la dà a una
  keymap o al minibuffer. Niente resta in un posto condiviso, e una domanda
  fatta dalla risposta a un'altra sono due forme, non due scritture nello stesso
  posto. Per lo stesso motivo `close-buffer` passa una lambda con dentro il
  nome del buffer.
+ *I dati appesi a un buffer stanno nel buffer.* Un modulo che deve ricordare
  qualcosa di un buffer avrebbe due alternative peggiori: una variabile globale
  con il nome del buffer per chiave, che sbaglia quando il buffer cambia nome e
  resta dopo che è chiuso, o il testo del buffer, che va bene solo per ciò che
  si mostrerebbe comunque. La chiave ha il prefisso `lisp:`, perché un valore di
  Lisp e uno di Rust con lo stesso nome non si scontrino.
+ *Una divisione con una misura fissa la finestra divisa.* Un elenco di file
  che vuole restare largo 40 colonne deve tenerle quando la cornice cambia
  misura, ed è il file accanto che deve crescere; ed è ciò che vuol dire
  `split-window-right SIZE` in Emacs.
+ *Un argomento che manca e uno sbagliato sono lo stesso errore.* Un lettore
  riceve un `Option`, ciò che dà `args.get(n)`, e riferisce un argomento
  assente come un nil del tipo sbagliato: chiamare senza niente dove va una
  stringa è sbagliato come chiamare con un numero, e «expected String, got nil»
  lo dice in una frase. Una primitiva per cui conta l'arità lo dice da sé, con
  `WrongNumberOfArguments`, perché è un'altra lamentela.
+ *I lettori leggono, non interpretano.* Nessun lettore sa che cosa significhi
  un argomento: non c'è un `pattern_arg` né un `prompt_arg`, perché un modello e
  un prompt sono tutti e due il primo argomento come stringa. Ciò che cambia tra
  i chiamanti è il messaggio d'errore, che è un parametro.
+ *Ogni modulo registra le sue primitive.* Un `Registry` è un valore, e si passa
  a ogni modulo: le registrazioni stanno accanto al codice che nominano, e
  `install_primitives` è l'elenco dei moduli e niente altro. Due macro scritte
  dentro `install_primitives` si potrebbero chiamare solo da lì, e ogni
  registrazione starebbe a due file dalla sua primitiva.
+ *Un comando in Rust si registra con la sua specifica.* `into.command` lega il
  nome e registra il comando in una chiamata sola, così la specifica degli
  argomenti sta accanto all'implementazione e alla docstring, e non in un file
  `.lisp` che potrebbe divergere o non caricarsi. Un comando scritto in Lisp
  passa da `defcommand`, che diventa un `defun` e un `register-command`; tutti e
  due finiscono nello stesso registro.
+ *La raccolta degli argomenti è in Rust.* La catena dei prompt,
  `advance_pending` con le tre callback di `commands.rs`, è il modo in cui un
  comando riceve i suoi argomenti, e deve esserci anche se nessun file `.lisp`
  si è caricato. Le callback leggono il tipo dell'argomento dal comando in
  attesa, così una primitiva sola serve ogni argomento.
+ *La fonte dice anche i limiti del testo.* Solo la fonte sa che cosa sta
  completando: in `foo-ba|` un simbolo, in `/usr/lo|` l'ultimo componente del
  percorso e non la barra prima, dentro una stringa forse la stringa intera. Una
  fonte che desse solo i candidati lascerebbe a `completion-at-point` di
  indovinare quali caratteri sostituire: un'ipotesi sola per tutte le fonti,
  sbagliata per tutte meno una.
+ *Il confronto con ciò che è scritto sta in un posto solo.* Una fonte risponde
  «che cosa può stare qui», non «che cosa corrisponde a ciò che si è scritto».
  Un posto solo dà una risposta sola a che cosa voglia dire corrispondere, e un
  posto solo dove cambiarla: legare `*completion-filter-function*` rende
  approssimate tutte le fonti insieme, senza toccarne nessuna.
+ *Le fonti si uniscono, non si sfidano.* Emacs prende la prima che risponde, e
  lì basta, perché le sue fonti sono di un modo. Qui la risposta utile a `comp`
  in un buffer Lisp sono sia le funzioni `comp…` sia le parole già nel buffer, e
  una gara ne nasconderebbe una secondo l'ordine di una lista che l'utente non
  vede. Due fonti che completano testi diversi non possono avere ragione tutte e
  due, e la seconda si salta: per questo le fonti di nomi hanno una regola sola
  per che cosa sia un simbolo, e una che leggesse altri caratteri sparirebbe da
  ogni lista.
+ *Il completamento: il meccanismo in Rust, le fonti in Lisp.* Il registro delle
  fonti e l'unione sono il meccanismo, da cui passano ogni fonte e ogni
  presentatore. Ciò che una fonte sa, i nomi dei file, le parole del buffer, i
  nomi dell'interprete, è Lisp, in `completion-at-point.lisp`, e si sostituisce
  una fonte alla volta.
+ *Ciò che una scelta sostituisce sta in una variabile alla radice.* Un
  presentatore può essere un modulo Lisp che decide dopo qualche tasto, quando il
  comando che ha offerto e chi l'ha chiamato sono finiti:
  `indent-for-tab-command` completa dal suo corpo, e una variabile legata lì non
  ci sarebbe più. In una variabile lo stato si vede anche da chi cerca un
  errore. La fine segue ciò che si scrive nel frattempo, spostata della
  differenza di lunghezza del buffer: senza, scegliere `abce` dopo aver scritto
  `e` dietro `ab` lascerebbe `abcee`.
+ *Chi offre più tardi riceve il candidato offerto, non il testo messo.* Ciò
  che serve dopo la scelta --- una modifica in più altrove nel buffer, un
  dettaglio da mostrare --- è nella coppia `(VALUE . DESCRIPTION)` che si è
  offerta, e il testo solo costringerebbe chi chiama a tenersi una tabella dai
  valori alle voci. Il candidato si ritrova per valore perché il presentatore
  risponde con il valore. Scartato: chiamare la funzione anche senza una
  scelta, con nil: chi la scrive dovrebbe distinguere «niente» da «non
  ancora».
+ *Il punteggio premia gli inizi di parola e i caratteri vicini.* Sono ciò che fa
  vincere un'abbreviazione delle parti su una dispersione casuale delle stesse
  lettere: `cap` è fatto degli inizi di `completion-at-point`. Il modello intero
  vale di più, perché tre lettere ognuna all'inizio di una parola valgono quanto
  tre di fila, e `abc` metterebbe `a-b-c-x` alla pari con `abc`. La lunghezza
  conta poco, divisa per quattro: separa candidati molto diversi senza scavalcare
  una corrispondenza molto migliore.
+ *Ogni carattere si prende dove viene per primo.* Il miglior allineamento del
  modello in un candidato è un programma dinamico per candidato a ogni tasto, e
  `find-file-recursive` ne passa cinquemila; il cammino da sinistra è lineare, e
  dove dà un punteggio diverso le due corrispondenze ci sono comunque.
+ *`fuzzy-filter` paga un'unità di carburante per candidato.* È la regola di
  `directory-files-recursive` e di `scan-buffer`: il lavoro cresce con la lista,
  e un'unità per la chiamata lascerebbe un ciclo su liste lunghe oltre il budget
  fatto per fermarlo. Ventimila candidati sono un cinquecentesimo del budget.
+ *Con un presentatore, Tab chiede i candidati una volta per testo.* Un secondo
  Tab sullo stesso testo non può cambiare la risposta, e la funzione che la dà
  può costare: quella del manuale elenca ogni pagina installata, sul thread che
  disegna. Il testo per cui sono stati chiesti si ricorda, e
  `completion-invalidate` lo dimentica per una lista che si sta ancora
  costruendo.
+ *Un prompt si apre sempre.* È come funziona `M-x`, e come l'utente eseguirebbe
  il comando che corregge un'impostazione sbagliata: una misura più grande del
  terminale diventa quella del terminale, con una colonna di margine per lato, e
  un valore senza senso in `minibuffer-width` o `minibuffer-height` vale quello
  predefinito invece di un errore.
+ *Un legame ha una forma sola.* Un simbolo che nomina una funzione diventa la
  sua chiamata, `(next-line)`, e il resto si esegue com'è scritto. La
  risoluzione esegue allo stesso modo un simbolo e una forma di un elemento, e
  per il tasto premuto non cambia nulla; cambia che una keymap tiene una forma
  sola, e chi la legge senza eseguirla, per descrivere un legame o trovare dove
  un comando è legato, non ne deve conoscere due. `define-key` e
  `set-transient-keymap` passano dalla stessa funzione: un legame scritto in un
  modo vuol dire ciò che vuol dire scritto nell'altro.
+ *Le risposte dell'aiuto sono in Rust, le pagine in Lisp.* Una pagina di testo
  in un buffer si può sostituire con una finestra con dei pulsanti senza che le
  risposte cambino. Le risposte no: un comando d'aiuto è creduto, e uno che un
  modulo mancante potesse sbagliare in silenzio sarebbe peggio di nessuno. Quale
  keymap vince è una regola scritta una volta in `Modes` ed eseguita a ogni
  tasto, e l'aiuto chiede quella: un legame riferito e uno premuto non possono
  essere diversi.
+ *Si cerca nel buffer, non nel file, quando il buffer ha modifiche.* Il buffer
  è ciò che è vero: un file aperto con modifiche non salvate non è più la sua
  copia su disco, e una ricerca che leggesse il disco riferirebbe testo che non
  c'è più, con posizioni che portano altrove. Un buffer salvato si lascia alla
  lettura del file, che dà lo stesso testo senza prendere il lock del buffer per
  ogni file.
+ *La risalita aspetta un tempo limitato, e risponde `timeout`.* Chi chiede la
  directory che contiene un nome la vuole subito, come valore: per la riga di
  stato, per decidere dove parte un comando. Ma ogni passo della risalita è una
  `stat`, e su un mount di rete che non risponde una `stat` non torna. La
  risalita gira quindi su un thread suo e chi chiama l'aspetta per un tempo
  limitato; oltre, riceve un simbolo distinto da nil, perché «non c'è» e «non lo
  so ancora» portano a scelte diverse, e la risposta arriva nella memoria da
  sola. Comporta che chi chiama deve distinguere tre risposte, e che una
  risposta ricordata non vede il disco cambiare finché non la si dimentica.
  Scartate: una primitiva sincrona, che ferma l'editor quanto il mount; una
  solo asincrona con callback, che obbliga ogni chiamante a spezzarsi in due
  anche quando il disco è locale e la risposta è in memoria; una scadenza
  sulle risposte ricordate, che su un disco lento rifarebbe l'attesa a
  intervalli senza che nulla sia cambiato.
+ *L'indice dei file risponde subito con ciò che ha.* Chi chiede i file di un
  albero li vuole per offrirli, e un albero grande si visita in decimi di
  secondo su un disco locale e in minuti su uno di rete. La visita gira quindi
  sul suo thread, la risposta è ciò che ha trovato finora con uno stato che
  dice se è tutto, e la domanda dopo vede di più. Comporta che chi chiede
  distingue `walking` da `complete`, e che un indice ricordato non vede un file
  nuovo finché non si rivisita: dopo `file-index-max-age`, o con
  `file-index-forget`. Scartate: una visita sincrona come quella di
  `directory-files-recursive`, che ferma l'editor per tutto l'albero e
  obbliga a un limite basso; un'attesa limitata come quella della risalita,
  che un albero grande supera sempre, e che non dà i primi file a chi li
  potrebbe già usare; una callback alla fine sola, che lascerebbe vuoto il
  prompt per tutta la visita.
+ *La sintassi di `.gitignore` è scritta a mano.* Serve una parte piccola di
  ciò che un crate come `ignore` fa: leggere le righe, confrontarle con un
  percorso, sapere quale vince. Scritta qui è `host/ignore.rs`, senza
  dipendenze, e la visita resta una, con il suo `keep_going` e i suoi blocchi.
  Comporta che non si leggono `.git/info/exclude`, `core.excludesFile` e i
  `.gitignore` sopra la radice, che maiuscole e minuscole contano sempre, e che
  una riga con una classe `[:nome:]` non si capisce e si salta: può restare un
  file che git nasconderebbe, mai sparirne uno che mostrerebbe. Scartato: il
  crate `ignore`, che porta con sé `globset`, `walkdir` e una visita sua, che
  non conosce lo `Stop` del WorkManager.
+ *Le regole sono parte della chiave.* Due chiamanti che visitano la stessa
  directory con regole diverse hanno due indici, e nessuno dei due rifà la
  visita dell'altro a ogni domanda. Costa che l'indice non si restringe: chi
  vuole meno file con regole diverse ne visita un altro.
+ *Una ricerca nei file ha un thread suo, una nel buffer no.* Una ricerca in un
  albero dura quanto dura: qualche migliaio di file è un attimo, una home no, e
  non si sa prima di cominciare. Sul suo thread l'editor continua, e i risultati
  compaiono man mano, che è anche come si distingue una ricerca lenta da una
  bloccata. Il testo di un buffer è già in memoria, e la scansione è una passata:
  un altro thread costerebbe più di quanto risparmia, e farebbe lampeggiare
  `occur`.
+ *I comandi del percorso lavorano sulla lista corrente.* `M-g n` si preme nel
  file che si sta correggendo, non nella lista, che quindi non si legge dallo
  schermo: i comandi lavorano sulla lista prodotta per ultima, finché il suo
  buffer vive. Sono primitive, e non funzioni di un modulo, così ogni produttore
  di una lista li ha senza dipendere dal modulo scritto per primo: una
  compilazione, una ricerca e un linter fanno una lista e la percorrono con gli
  stessi tre tasti.
+ *Una lista che cresce si aggiorna prima di ogni passo.* Una ricerca sa tutto
  ciò che ha trovato quando finisce; una compilazione no, la sua uscita arriva
  riga per riga. Ricostruire la lista a ogni riga sarebbe un'analisi per riga;
  non ricostruirla farebbe percorrere a `M-g n` ciò che il compilatore diceva
  trenta secondi prima. Un produttore la cui lista cresce attacca con
  `buffer-put` una funzione sotto `results-refresh`, chiamata con il nome della
  lista prima di ogni passo; uno la cui lista è completa non attacca nulla e non
  paga nulla.
+ *Il percorso sopravvive a una lista sostituita.* Una lista che cresce si
  attacca di nuovo a ogni passo, e un percorso che ricominciasse ogni volta
  offrirebbe per sempre il primo errore, sembrando funzionare. Si tiene l'indice
  e non la voce, perché una lista che cresce cresce in fondo: la terza voce è
  ancora la terza. Un produttore che riordina ritrova il percorso più o meno
  dov'era, che è meglio che in cima.
+ *Grammatica e tabella dicono cose che si sovrappongono, separatamente.* Una
  grammatica dice che aspetto ha il testo, una tabella che cosa è: un modo può
  colorare un commento di documentazione diversamente da uno normale, e sono
  tutti e due commenti. E lo scanner deve lavorare su un buffer la cui
  grammatica non è ancora stata applicata: la colorazione si calcola su un altro
  thread, e `C-M-f` non la può aspettare.
+ *Un modello sbagliato costa solo sé stesso.* Una grammatica è configurazione:
  un modello rotto in un modulo di lingua costa quel modello, che il log
  riferisce, e non tutto il file in cui è scritto. Così un'espressione di
  `add-auto-mode`, e una risposta malformata di una fonte di completamento, che
  costa quella fonte e non il completamento.
+ *`regexp-opt` di nessuna parola non corrisponde a niente.* Un'alternativa vuota
  corrisponde ovunque, e una regola fatta così colorerebbe ogni posizione. Il
  modello onesto non corrisponde mai: una classe di nessun carattere,
  `[^\s\S]`, perché il motore non ha il lookahead con cui scrivere `(?!)`.
+ *La vista predefinita della sostituzione è la più semplice che funzioni.* Una
  keymap transitoria di cinque tasti sul buffer, perché la sostituzione sia
  completa senza configurazione, come il minibuffer ha un prompt predefinito.
  Una vista con un'anteprima e due pulsanti lega `*replace-read-function*` e
  chiama gli stessi verbi; niente in `replace.rs` deve sapere che c'è.
+ *La directory di una chiamata è del thread, e un lavoro se la porta.* Un
  campo di `EditorState` la farebbe vedere ai passi dei lavori che girano
  intanto sull'esecutore, e una variabile Lisp legata con `let` non la
  leggerebbe il Rust, che non ha l'ambiente. Per thread, come i dati di
  corrispondenza e il carburante, un passo e un comando non si vedono. Un
  lavoro la prende quando nasce, perché ciò che nasce dentro la chiamata sta
  dove la chiamata lo ha messo, come un comando di shell: un modulo che avvia
  una visita in sfondo in un'altra directory non deve ripeterla in ogni passo.
  Scartato: cambiare la directory del processo, che si vede da tutti i thread
  e da ogni comando già partito.
+ *Le segnalazioni stanno in un deposito del nucleo, che non sa chi lo usa.*
  Un deposito per produttore farebbe scrivere a ogni cliente --- lo schermo,
  una lista, un modulo che conta --- una domanda per ognuno, e due produttori
  sullo stesso file non si vedrebbero. Uno solo risponde a tutte e tre le
  domande con una tabella, e un produttore è un nome: il deposito non sa se è
  una build o un server. Scartato: tenerle nei buffer, che non ci sono quando
  il file è chiuso, ed è proprio allora che una build ha più da dire.
+ *Un produttore sostituisce, non aggiunge.* Chi ha guardato di nuovo un file
  sa tutto ciò che vi trova; dire anche ciò che non trova più gli farebbe
  tenere una copia di ciò che ha detto prima. La sostituzione in blocco toglie
  le segnalazioni risolte senza che nessuno lo chieda, e non lascia vedere
  metà di un aggiornamento.
+ *La posizione è del produttore, più un marcatore quando il file è aperto.*
  Il produttore conta righe e colonne sul testo che ha letto; un marcatore
  segue le modifiche fatte dopo, finché il buffer c'è. Una segnalazione su un
  testo cambiato si dice vecchia (`:stale`), confrontando la `version` del
  buffer, finché il produttore non la sostituisce: il deposito non prova a
  indovinare se la modifica l'ha risolta. Scartati: gli offset soli, che per un
  file chiuso il produttore non ha, e il ricalcolo dal contenuto, che costa una
  lettura del file per una risposta che resta un'ipotesi.
+ *Le colonne restano nell'unità del produttore, e le converte il deposito.*
  Un produttore che conta in unità UTF-16 o in byte può convertire da sé solo
  nel testo di un file aperto: per uno chiuso darebbe colonne che, aperto il
  file, farebbero i marcatori al posto sbagliato dopo un carattere che occupa
  più di un'unità. Il deposito converte dove c'è il
  testo, qualunque sia il momento in cui il file si apre. L'unità sta in ogni
  `Finding` e non nel `Set`, perché serve a leggere `start` ed `end` e una
  `Finding` viaggia anche da sola, in un `Located` o in un `FindingMark`;
  `finding-set` la prende una volta per chiamata, così un produttore non ne
  mescola due. Il posto letto dai marcatori si dà in caratteri, perché la
  lista e `M-g n` leggono così le colonne. Scartati: l'unità nel `Set`, che
  `Located` e `FindingMark` avrebbero dovuto portare a parte, e una per voce,
  che permetterebbe di mescolarle.
+ *Il lock delle segnalazioni non si tiene mai con quello di un buffer.*
  Prenderli insieme avrebbe messo `findings` nell'ordine dei lock, prima o dopo
  i buffer, e ogni percorso futuro avrebbe dovuto rispettarlo. Le operazioni
  li prendono uno dopo l'altro, e una generazione per sostituzione riconosce i
  marcatori fatti per un insieme che nel frattempo è stato sostituito, che si
  tolgono. Il costo è un marcatore fatto e tolto, di rado.
+ *Una segnalazione, in Lisp, è una lista di proprietà.* Un vettore o una
  lista per posizione obbligherebbero chi legge a ricordare l'ordine, e una
  proprietà in più, domani, a cambiarlo; una lista di proprietà si legge per
  nome e si allarga senza rompere nessuno. risp non ha `plist-get`: si legge
  con `memq` e `nth`, come mostra la pagina.

// ===========================================================================
= Il lavoro remoto <remoto>
// ===========================================================================

Un file può stare su un'altra macchina, e il suo nome lo dice:
`/ssh:[UTENTE@]HOST[#PORTA]:PERCORSO` (@nomi-file). Questo capitolo descrive
come l'editor arriva a un file partendo dal nome, e come lavora su un'altra
macchina attraverso SSH: ne apre e salva i file, ne elenca le directory con
dired, vi fa girare una shell con eshell, vi compila e cerca, e parla con un
server di un linguaggio che gira là, accanto ai file.

L'editor si taglia in due in due punti. Il taglio al disco tiene qui il testo,
i buffer e il Lisp, e un agente sull'altra macchina fa ciò che tocca i suoi
file e i suoi processi (dallo smistamento fino a @remoto-piattaforme). Il
taglio allo schermo (@remoto-schermo) fa girare là un rsedit con tutto
dentro, e quello di qui manda i tasti e disegna. I due condividono ssh, le
cornici di `wire/` e le regole dei socket, e si completano: il primo serve
sulle reti lente e quando si lavora su file locali e remoti insieme, il
secondo sulle reti vicine e per riprendere una sessione.

#key[
  *Le regole, in sei righe.*
  + *Un nome dice dove.* `/ssh:HOST:/percorso` è un file di un'altra macchina,
    e la directory di un buffer remoto fa partire là anche i processi.
  + *Una connessione per macchina, tenuta.* La apre OpenSSH; file, shell e
    server dei linguaggi passano tutti di lì, senza un'altra autenticazione.
  + *Dall'altra parte, lo stesso codice.* `rsedit-agent` esegue le operazioni
    con le funzioni che l'editor usa sul disco di qui.
  + *Una domanda, un giro.* Ciò che chiederebbe molti giri --- una risalita,
    una visita, una ricerca --- si fa dall'altra parte, e torna una risposta.
  + *Il thread dei comandi non aspetta la rete.* Ciò che può durare usa le
    varianti asincrone; ciò che è sincrono ha una scadenza e una memoria breve.
  + *Nessun crate nuovo.* La crittografia e l'autenticazione sono di OpenSSH;
    il protocollo è scritto a mano.
]

Chi usa l'editor vede questo:

```text
C-x C-f /ssh:dev:/home/leo/proj/src/main.rs    il file, su dev
C-x d   /ssh:leo@10.0.0.7#2222:/etc/            dired su un altro host
M-x eshell        (in un buffer di dev)          una shell su dev
M-x compile, C-x p ...                           compilano e cercano su dev
M-x lsp-mode      (in un file di dev)            il server gira su dev
M-x remote-list                                  le connessioni, il loro stato
rsedit --attach dev:lavoro                       la sessione «lavoro» su dev,
                                                 ripresa dov'era
```

`dev` è un nome di `~/.ssh/config`: chiavi, utente, porta, `ProxyJump` e
cifrari sono quelli che l'utente ha già scritto per ssh. Le misure, la
sicurezza e le scelte di fondo, comuni ai due tagli, sono in fondo al
capitolo (@remoto-misure, @remoto-sicurezza, @remoto-scelte); ciò che resta
da decidere o da provare in @remoto-aperto.

== Lo smistamento <smistamento>

Un'operazione sui file dell'utente comincia chiedendo su quale macchina va
fatta. `EditorState::host_of(nome)` (`editor/directory.rs`) risponde con un
`Host` e il percorso che nomina il file su quella macchina. `Host` ha due
varianti: `Local`, questa macchina, e `Remote(Arc<Connection>)`, un'altra,
raggiunta attraverso la connessione al suo agente (@remoto-connessione).
`host_of` risponde `Remote`, con il percorso dopo il prefisso, quando il
prefisso del nome (`split_remote`) ha una connessione nel compartimento
`connections` (`managers/connections.rs`, con la sua metà della facciata in
`editor/connections.rs`), che `EditorState::connection` apre, senza
aspettarla, se manca (@remoto-connessione); altrimenti, per un prefisso che
non nomina una macchina, `Local` con il nome intero. Le operazioni sono metodi di `Host`
(`host/mod.rs`), e `Local` le fa con le funzioni di `host/local.rs` e, per i
file visitati, di `host/disk.rs` (@file-su-disco):

#ref-table(
  columns: (4.4cm, 1fr),
  header: ([Metodo], [Chi lo usa]),
  [`exists`], [`file-exists-p`: c'è qualcosa, anche un collegamento simbolico rotto.],
  [`resolves`], [La visita dei risultati: c'è il file a cui il nome porta.],
  [`is_dir`], [`file-directory-p`, `directory-files-recursive`, e `cd` e chi vuole una directory attraverso `existing_directory`.],
  [`entry_count`, `delete`], [`directory-entry-count`, `delete-file`.],
  [`rename`, `copy`], [`rename-file`, `copy-file`. Un rifiuto è un `Refusal`: il nome d'arrivo c'è già, una directory da copiare senza RECURSIVE o dentro se stessa, un errore del disco.],
  [`walk_files`], [`directory-files-recursive` e `grep--scan`.],
  [`index`], [`file-index`: la visita dell'indice, `walk`, con le `Rules` e i file di esclusione letti da `host/ignore.rs` (@indice-file).],
  [`holds`], [`locate-dominating-file`: c'è qualcosa, anche un collegamento rotto, in una directory della risalita (@risalita).],
  [`read_to_string`], [`read-file-to-string`.],
  [`file_text`], [`grep--scan`: il testo di un file nella sua codifica, nessuno se non si legge o sembra binario (@ricerche).],
  [`list_dir`, `file_completions`], [`list-dir`, `file-name-completions` e il completamento del codice `f`.],
  [`stat`], [`find-file` e `find-file-async`: se il nome è una directory, o non c'è.],
  [`try_stamp`], [`save-buffer`, `write-file`, `start_save` e il controllo del watcher: il timbro del file ora.],
  [`read_stable`, `read_stable_bytes`], [`find-file`, `revert-buffer`, `start_revert`, `find-file-async` e il watcher: i byte e il timbro, letti dall'host; `read_stable` li decodifica qui.],
  [`write_checked`], [`save-buffer`, `write-file` e `start_save`.],
)

`Remote` fa ogni metodo con una richiesta all'agente (@remoto-protocollo), e
rilegge la risposta nel tipo che `Local` darebbe. `stat`, `try_stamp`,
`is_dir` e `resolves` chiedono `Stat`, che segue i collegamenti; `exists` e
`holds` chiedono `Locate` del nome a partire dalla sua directory, che risponde
quella directory quando lo contiene, anche come collegamento rotto.
`entry_count`, `list_dir` e `file_completions` chiedono `List`: l'ordine, la
barra dopo le directory e il filtro del completamento (`completions_in`, la
metà di `local::file_completions` che non elenca) si fanno qui, e il
completamento toglie il prefisso alla directory che elenca. `read_to_string`,
`file_text` e `read_stable_bytes` chiedono `Read`, il cui primo `Part` è il
timbro del file aperto, e decodificano qui; `write_checked` manda `Write` e
poi i byte in `Part`; `delete`, `rename`, `copy`, `walk_files` e `index`
chiedono l'operazione del loro nome. Una domanda aspetta al più due secondi
ogni cornice della risposta, e su una connessione che non risponde fallisce
subito senza mandare nulla. `walk_files` e `index` aspettano invece finché
`keep_going` lo permette, e glielo chiedono ogni 50 ms: quando dice di no, la
richiesta si cancella. Un errore della connessione diventa ciò che `Local`
risponde per un errore del disco: `false`, `None`, un `io::Error`, una visita
fermata.

`host/` sta nella mappa di `lib.rs` dopo `text/` e non conosce l'editor: ciò
che gli serve glielo passa chi lo chiama, e `layering_tests` controlla che
non nomini `EditorState` e che non usi nulla di ciò che gli sta sotto nella
mappa. Ci passano per ora le primitive del disco (@disco), `list-dir`, il
completamento dei nomi, il controllo della visita dei risultati, la lettura e
la scrittura dei file visitati, la risalita, l'indice e la ricerca nei file.
Ci passano anche i processi: `process-start`, `shell-command-start` e
`shell-command-to-string` descrivono il loro con uno `Spec`, che
`host::local::spawn` avvia, e ciò che si fa a un processo avviato è in
`host/process.rs` (@processi-figli); sulla macchina che `connected_host` dà
per la directory, e su un'altra lo `Spec` va all'agente (@remoto-processi).
Restano nell'editor ciò che non tocca il disco ---
`dominating_directory` in `editor/locate.rs`, lo stato dell'indice in
`editor/file_index.rs` --- e, dei processi, l'elenco delle variabili di
`setenv` (`apply_environment`) e la lista di quelli da uccidere all'uscita
(`remember_child_process`, `kill_left_over`).

La regola: fuori da `host/` nessuno tocca il disco né avvia un processo. La
controlla `host_boundary_tests`, che legge dal disco ogni file di `core/src`
fuori da `host/` e dai test, commenti esclusi, e fallisce se uno nomina
`std::fs`, `fs::`, `.exists()`, `.is_dir()`, `.is_file()`, `metadata(`,
`read_dir(`, `canonicalize(` o `Command::new`. Fanno eccezione i file
dell'elenco `ALLOWED`, ciascuno con il suo motivo: quelli che toccano solo i
file dell'editor stesso --- configurazione, dati distribuiti, cache, copie di
recupero, sessione, log --- cioè `paths.rs`, `shipped_data.rs`,
`editor/boot.rs`, `editor/loader.rs`, `editor/session.rs`, `editor/log.rs`,
`managers/log.rs`, `editor/file_io.rs`, `jobs/autosave.rs`, e
`primitives/files.rs` e `primitives/file_io.rs` per la copia di recupero di un
file. Un file nuovo è controllato senza essere elencato; uno dell'elenco che
non tocca più il disco ne esce, perché il test lo segnala.

Tre decisioni:

+ *Un punto solo per il disco.* Perché un file possa stare su un'altra
  macchina, le primitive non devono sapere dove sta: se ognuna chiamasse
  `std::fs` e guardasse il nome da sé, la scelta tra le macchine sarebbe
  ripetuta, e a modo suo, in ogni file. Le operazioni sui file dell'utente
  passano quindi da `host_of` e da `Host`, e il disco di questa macchina lo
  chiede `host/local.rs`, che ne avvia anche i processi; un'altra macchina
  cambierà `Host`, non le primitive.
  Il costo è un passaggio in più per ogni operazione, e alcune funzioni senza
  editor spostate lontano da chi le usa. Restano fuori i file dell'editor
  stesso --- configurazione, dati distribuiti, cache, copie di recupero,
  sessione, log ---, che sono sempre di questa macchina (@directory), e
  `host_boundary_tests` ne tiene l'elenco. Scartato: un controllo del
  prefisso remoto in ogni primitiva.
+ *Un processo descritto, non costruito.* Le primitive costruivano ciascuna
  il suo `Command`, con l'ambiente, le pipe e il gruppo messi a modo loro; un
  `Command` però non lascia la macchina. Ora dicono che cosa vogliono con uno
  `Spec`, dati e nient'altro, e il `Command` lo fa `host::local::spawn`, in un
  posto solo: lo stesso `Spec` potrà andare a un'altra macchina. Il costo sono
  le variabili copiate in un elenco a ogni avvio, e un `Process` con un caso
  per ciascuna delle due macchine (@remoto-processi). Scartato:
  passare a `host/` un `Command` già pronto.
+ *Ogni operazione una richiesta.* Chi chiama non deve sapere quale macchina
  ha davanti, e un'altra macchina deve quindi rispondere come questa. `Remote`
  fa ogni metodo con una richiesta del protocollo che c'è, e ne rilegge la
  risposta nello stesso tipo di `Local`; ciò che `Local` calcola sui nomi ---
  l'ordine, la barra delle directory, il filtro del completamento, la
  decodifica --- `Remote` lo calcola qui, su ciò che l'agente ha elencato o
  letto. Il costo è un giro sulla rete per ogni domanda, e un `exists` che
  chiede `Locate` e non `Stat`, che segue i collegamenti e darebbe assente uno
  rotto. Scartato: un'operazione dell'agente per ogni metodo, che allargherebbe
  il protocollo per ciò che le sue operazioni già dicono.

== Il protocollo <remoto-protocollo>

Due processi che lavorano insieme --- l'editor e il suo agente sull'altra
macchina, un server e lo schermo di un client --- si parlano con cornici.
`wire/` le scrive e le legge, con i loro campi; `screen/` ci scrive le
fotografie e gli eventi del front-end. `wire/` è il primo della mappa e non
conosce l'editor: l'agente lo usa così com'è (@remoto-agente). Ciò che solo
l'editor ne userà e ancora non usa --- `Hello::read`, `Install` --- per ora
lo leggono soltanto i test, e fuori dai test
porta `#[cfg_attr(not(test), expect(dead_code))]`: l'aspettativa fallisce, e
si toglie, quando l'editor lo usa. `screen/` lo usa il server delle sessioni
(@remoto-schermo), attraverso ciò che `lib.rs` ne esporta; `read_snapshot` e
`write_snapshot`, una fotografia fuori da una cornice, li nominano solo
`screen_tests`, e portano `#[cfg_attr(not(test), expect(unused_imports))]`.
Viene dopo `ui/`, e usa solo ciò che gli sta sopra: `ui/`, `input.rs`, `wire/`.

Una cornice (`wire/frame.rs`) ha nove byte di testata, little-endian --- la
lunghezza del contenuto in un `u32`, il tipo in un `u8`, il numero in un
`u32` --- e poi il contenuto, al più `MAX_FRAME`, 1 MiB. Il numero è quello
della richiesta, del canale o della fotografia. I tipi sono di un protocollo:
`FrameKind` è il tratto che li legge e li scrive in un byte, e lo hanno `Kind`
per l'agente e `Message` per lo schermo. `read_frame` risponde `None` quando
lo stream finisce tra due cornici; uno stream che finisce dentro una è
`Truncated`, e una lunghezza oltre `MAX_FRAME` o un tipo sconosciuto sono
errori trovati prima di leggere il contenuto. `write_frame` rifiuta un
contenuto troppo lungo prima di scriverne un byte.

Il contenuto è una fila di campi senza nome, che `Writer` scrive e `Reader`
rilegge nello stesso ordine (`wire/fields.rs`):

#ref-table(
  columns: (3.4cm, 1fr),
  header: ([Campo], [Sul filo]),
  [`u8` … `i64`], [Interi a larghezza fissa, little-endian. `bool` è un `u8`, 0 o 1.],
  [`count`, `bytes`, `text`], [Una lunghezza `u32`, poi gli elementi o i byte. `text` è UTF-8. Un conteggio oltre i byte che restano si rifiuta prima di allocare.],
  [`path`], [I byte del nome: su Unix un nome non è per forza UTF-8.],
  [`stamp`], [Il timbro di un file: i secondi dall'epoca in un `i64`, i nanosecondi in un `u32` --- `NO_INSTANT` se l'istante manca --- e la lunghezza in un `u64`. Si scrive da una lunghezza e un `FileTime`, e si rilegge negli stessi: secondi e nanosecondi come sono sul filo, senza passare per un `SystemTime`, che ha la risoluzione del sistema che lo tiene. Un timbro si confronta soltanto, e deve tornare all'altra macchina com'era (@remoto-file). Non nomina il tipo di `buffer/`.],
  [`failure`], [Un errore, `Failure`: il genere, come indice in `ERROR_KINDS`; il codice del sistema che l'ha dato, in un `i32`, zero per nessuno; il messaggio.],
)

Un campo tagliato è `Truncated`, uno che contiene ciò che non può --- un
`bool` che vale 2, un testo non UTF-8 --- è `Invalid`, e `finish` rifiuta i
byte che avanzano. `wire/agent.rs` ha i tredici tipi dell'agente, `Kind`, le
operazioni di una richiesta in un `u8`, `Op`, e le due forme stabili: il
saluto, `Hello`, e gli argomenti di `Install`. `PROTOCOL`, la versione che il
saluto porta, cresce quando cambia ciò che le due parti si dicono: è 2 da
quando l'agente apre i pty, con `Pty` e `Resize` (@term-remoto).

`screen/` scrive una `FrameSnapshot` con `write_snapshot` e la rilegge con
`read_snapshot`, intera o come differenza da una fotografia che l'altra parte
ha, nominata dal suo numero. Una differenza scrive per intero ciò che è
piccolo --- la riga dell'eco, il menu, i separatori, la testata di ogni vista
---, la barra delle tab e il tema solo quando sono cambiati, e di ogni vista
allo stesso indice dice se è uguale, nuova, o quali righe
sono cambiate: il testo, la cella del margine e le evidenziazioni di ogni riga
diversa. Le facce viaggiano come id: le disegna il tema della stessa
fotografia, che viene dallo stesso processo (`Face::from_id`,
`Theme::styles`, `Theme::from_styles`, visibili solo nel crate). Gli eventi
del front-end sono `Input` --- un tasto, un incolla, il mouse, la dimensione,
il focus (dalla versione 4 di `SCREEN_PROTOCOL`) --- e la conferma di una fotografia è una cornice `Ack` con il suo numero.
Dalla versione 5 la fotografia porta ciò che un terminale usa (@term-schermo):
uno stile ha tre colori facoltativi --- primo piano, sfondo, sottolineatura,
ognuno con un `u8` che dice se è un RGB o un indice ---, otto attributi in un
`u8` e lo stile della sottolineatura; un'evidenziazione ha il suo stile
scritto dentro, facoltativo; la testata di una vista la forma del cursore; il
tema, dopo gli stili, i sedici colori della sua tavolozza. Dalla versione 6
il client manda, prima del suo primo `Resize`, la cornice `Capabilities`: un
conteggio di voci, ognuna il codice `u16` di una capacità e il suo valore in
byte, e chi legge salta le voci che non conosce (@capacita). Dalla versione 7
la testata di una vista porta, dopo la larghezza del margine, la sua scala:
i bit dell'`f32`, che danno lo stesso numero, e chi legge rifiuta una scala
che non sia un numero positivo (@zoom). Un client di una versione prima è
rifiutato al saluto. Il
saluto dello schermo, `ScreenHello`, dice `SCREEN_PROTOCOL` e la versione di
rsedit. Le richieste del client, i menu, lo stato del front-end e quello della
sessione sono le cornici `Request`, `Menu`, `State` e `Status`
(@remoto-schermo).

Tre decisioni:

+ *Binario scritto a mano.* L'agente deve essere piccolo, i byte di un file e
  i messaggi di un server LSP devono passare come sono, e le stesse cornici
  servono all'agente e allo schermo. Cornici e campi sono quindi scritti a
  mano: un `Writer` e un `Reader` di qualche centinaio di righe, nessun crate,
  nessun ricodificare. Il costo è che ogni tipo si scrive due volte, in
  scrittura e in lettura, e che un campo aggiunto da una parte va aggiunto
  dall'altra: le andate e ritorno dei test se ne accorgono, e `write_head` e
  `write_view_head` nominano ogni campo di `FrameSnapshot` e di
  `RenderableWindowView`, così che un campo nuovo non compila finché non si
  scrive. Scartato: `serde` con un formato binario, una dipendenza e un
  formato deciso altrove anche nell'agente; JSON o MessagePack, che
  ricodificano i byte.
+ *Saluto e Install stabili.* Un editor parla solo con l'agente che porta con
  sé, e il protocollo può cambiare senza compatibilità; ma un editor nuovo
  deve riconoscere un agente vecchio e sostituirlo. Restano quindi per sempre
  la testata della cornice, i codici di `Hello`, `Request`, `Part`, `Fail` e
  di `Op::Install`, il contenuto di `Hello`, gli argomenti di `Install` e la
  forma di un `Failure`, la cui tabella dei generi cresce solo in fondo (un
  genere sconosciuto si legge come `Other`). Lo stesso vale per lo schermo,
  dove il codice e la forma di `ScreenHello` non cambiano e
  `SCREEN_PROTOCOL` è separato da `PROTOCOL`: il server sopravvive agli
  aggiornamenti del client. `the_hello_and_install_keep_their_bytes` fissa i
  byte. Il costo è che il saluto non si arricchisce: ciò che servirà in più si
  chiede dopo, con una richiesta. Scartato: una versione per messaggio, o una
  trattativa delle capacità, inutili con un agente che si sostituisce.
+ *La fotografia per righe, il tema quando cambia.* A ogni tasto il server
  manda una fotografia, e intera porta ogni riga di ogni finestra; il tema,
  uno stile per faccia, non cambia quasi mai. Si manda quindi la differenza
  per righe dalla fotografia confermata, e il tema solo se è diverso da
  quello di lei, per `Arc` o per valore: chi legge tiene l'`Arc` che ha.
  L'ordine delle evidenziazioni tra righe diverse non cambia il disegno, ma
  la fotografia riletta deve essere uguale a quella scritta: viaggia come
  serie di righe, e solo quando è cambiato. Il costo è una fotografia tenuta
  per client, il confronto di ogni vista con la sua vecchia, e una vista che
  cambia indice mandata intera. Scartato: la differenza dei byte della
  fotografia intera, che la codifica tutta a ogni tasto e non sa dove comincia
  una riga; il tema in ogni fotografia.

== L'agente <remoto-agente>

L'agente risponde all'editor sull'altra macchina. È `serve_agent` (`agent/`),
pubblica in `lib.rs`: parla il protocollo su un input e un output --- lo stdin
e lo stdout del suo eseguibile --- ed esegue le operazioni con `host::local` e
`host::disk`, le funzioni dell'editor. Nella mappa viene dopo `host/`, e usa
solo ciò che gli sta sopra: `wire/`, `host/`, il `Pattern` di `text/` e il
timbro di `buffer/`.

Prima di tutto scrive il saluto, `Hello`, con il numero 0: la versione del
protocollo e quella di `rsedit_core`; l'hash FNV-1a a 64 bit del suo
eseguibile, in sedici cifre esadecimali, letto una volta per processo; il
sistema e l'architettura di `std::env::consts`; il nome della macchina,
`local::machine_name` (`gethostname` su Unix, `COMPUTERNAME` altrove);
l'utente, la home e la shell dell'ambiente (`USER`, `HOME`, `SHELL`, o
`/bin/sh`; `USERNAME`, `USERPROFILE`, `COMSPEC` su Windows); il `PATH` della
sessione, quello del suo processo: quello di login lo dà `Env`. Poi risponde
finché l'input non finisce, o finché per `SILENCE`, 60 s, non ne arriva
niente; ferma i processi che ha avviato, ed esce: ciò che è ancora in volo
non ha più nessuno che lo legga, e si perde. Dopo un `Install` finisce allo
stesso modo, e al posto di uscire esegue l'agente nuovo.

Mentre saluta, un thread suo, `agent-versions` (`agent/versions.rs`), toglie
le versioni vecchie che stanno accanto alla sua: ogni versione dell'editor
installa il suo agente in `rsedit/agent/VERSIONE/`, e senza questo passo ne
resterebbe uno per versione. Restano le due installate per ultime, per l'ora
in cui la loro directory è cambiata, e la propria, qualunque età abbia: un
editor vecchio che si collega non toglie quelle dei nuovi. `tidy` guarda solo
se l'eseguibile sta in `.../rsedit/agent/VERSIONE/rsedit-agent`: altrove, in
una directory di build, non tocca nulla. Una versione se ne va file per file
e poi la directory, e solo se contiene soltanto file dell'agente ---
`rsedit-agent`, `rsedit-agent.exe`, il `.old` di Windows, una copia rimasta a
metà, `rsedit-agent.PID` ---: una che contiene altro resta. Ciò che resta lo
dice una riga sugli errori dell'agente, che l'editor scrive nel registro; il
saluto non lo aspetta. Su Windows toglie anche il `rsedit-agent.old` che un
`Install` di prima ha lasciato accanto a sé, quando non è più in uso.

#figure(
  canvas(height: 3.2cm)[
    #node(2.4cm, 1.5cm, 3.6cm, 1.3cm, [input: \ legge e smista], fill: paper)
    #node(7.9cm, 0.6cm, 4.4cm, 0.8cm, [quattro thread del disco])
    #node(7.9cm, 2.5cm, 4.4cm, 0.8cm, [controllo, interattivo, grosso], fill: paper)
    #node(13.6cm, 2.5cm, 3.6cm, 0.8cm, [scrittore → output], fill: accent.lighten(85%))
    #carrow((4.2cm, 1.2cm), (5.7cm, 0.7cm), label: [richieste], dx: -0.1cm, dy: -0.35cm)
    #carrow((4.2cm, 1.8cm), (5.7cm, 2.4cm), label: [`Pong`], dx: 0.2cm, dy: 0.35cm)
    #carrow((7.9cm, 1.0cm), (7.9cm, 2.1cm), label: [risposte], dx: 0.8cm)
    #carrow((10.1cm, 2.5cm), (11.8cm, 2.5cm))
  ],
  caption: [I thread dell'agente. Chi legge non tocca il disco, e chi tocca il disco non scrive l'output.],
)

- *Chi legge.* Un thread, `agent-input`, legge le cornici; quello che chiama
  `serve_agent` le aspetta, al più `SILENCE`, e le smista: risponde a un
  `Ping` con un `Pong` dello stesso numero e contenuto, dà allo scrittore i
  `Pong` dei suoi `Ping`, raccoglie i pezzi di una `Write`, passa ogni
  richiesta completa al pool, alza il flag della visita o della ricerca che
  un `Cancel` ferma, e dà ai processi i loro `Data`, `Eof` e `Window`. Non
  tocca mai il disco, così un `Ping` ha sempre risposta. `Signal`, `Resize`
  e `Stop` li fa lui: sono un `kill` della shell o un `ioctl`, come per
  l'editor sul thread dei comandi. La lettura ha un thread suo perché chi smista possa smettere di
  aspettare: una lettura bloccata non si interrompe.
- *Il pool.* Quattro thread (`agent/ops.rs`) eseguono le operazioni: una
  `stat` appesa su un disco di rete ferma un thread, non l'agente.
- *Lo scrittore* (`agent/writer.rs`) tiene tre code e le svuota nell'output,
  e lo svuota a sua volta quando non ha altro da scrivere. Il controllo --- il
  saluto, le risposte brevi, i `Pong` --- esce tutto appena c'è. Poi
  l'interattivo, i dati dei processi, e il grosso, le risposte a pezzi, a
  turno, al più `PIECE`, 16 KiB, per turno. Una risposta lunga si taglia in
  pezzi di 16 KiB, e tutte le cornici di una richiesta passano dalla stessa
  coda, perché la fine non sorpassi i pezzi. Chi aggiunge al grosso aspetta
  quando in coda c'è già 1 MiB: un file grande non finisce tutto in memoria,
  e chi si ferma è un thread del pool.
- *I processi* (`agent/processes.rs`). `Spawn` va al pool, perché avviare un
  programma entra nella sua directory, che può stare su un disco che non
  risponde. Ogni processo ha poi i suoi thread: uno per ciascuna uscita, uno
  che ne scrive l'ingresso, uno che lo aspetta.
- *La sorveglianza* (`agent/watch.rs`). Un thread, `agent-watch`, guarda i
  file di ogni `Watch`, ognuno al suo intervallo, e manda un `Event` solo
  quando ciò che trova non è ciò che aveva trovato l'ultima volta.

*La finestra del grosso.* Del grosso, lo scrittore scrive al più una finestra
di byte che l'altra parte non ha ancora letto. Lo sa dai suoi `Ping`: ne manda
uno dopo ogni quarto di finestra, e uno quando la finestra è chiusa e gli
ultimi byte non ne hanno; il `Pong` dice che tutto ciò che c'era prima è
arrivato, perché l'altra parte legge in ordine. Dagli stessi `Pong` misura il
ritardo minimo e la banda --- i byte che due risposte successive confermano,
nel tempo tra loro, la più alta misurata, che cala di un ottavo a ogni misura
--- e la finestra è il doppio del loro prodotto, tra 64 KiB e 4 MiB; prima del
primo `Pong`, 64 KiB. Il doppio, perché con il prodotto soltanto una finestra
che non riempie la linea misurerebbe se stessa, e non crescerebbe. Chi legge
l'agente deve rispondere ai suoi `Ping`: chi non risponde gli chiude il grosso.

Le operazioni, con i campi di `wire/fields.rs` (@remoto-protocollo); il
numero di ogni cornice è quello della richiesta:

#ref-table(
  columns: (2.4cm, 4.6cm, 1fr),
  header: ([Operazione], [Argomenti], [Risposta]),
  [`Stat`], [un percorso], [`Reply`: lo stato del percorso.],
  [`StatMany`], [quanti, poi i percorsi], [`Reply`: quanti, poi lo stato di ogni percorso, nell'ordine.],
  [`Read`], [un percorso, il limite, `u64`], [Nel grosso: un `Part` con il timbro del file aperto, i suoi byte in `Part` di al più 16 KiB, una `Reply` vuota. `Fail` se il file non si apre, è più lungo del limite (`FileTooLarge`, prima di un byte) o è cambiato mentre lo si leggeva (`WouldBlock`): il timbro, ripreso dal file aperto alla fine, è diverso.],
  [`Write`], [un percorso; il timbro atteso, `bool` e timbro se ci deve essere un file; la lunghezza, `u64`; poi i byte, in `Part` dello stesso numero], [`Reply` con un `u8`: 0 e il timbro nuovo; 1, un conflitto, e il timbro trovato, `bool` e timbro; 2 e il testo di un esito incerto. Un errore è un `Fail`. È `write_checked` (@file-su-disco).],
  [`List`], [una directory], [Nel grosso: `Part` di circa 16 KiB, ognuno nomi e stati fino alla fine del contenuto, ordinati per nome; una `Reply` vuota; o un `Fail`.],
  [`Delete`], [un nome, testo; ricorsiva, `bool`], [`Reply` vuota, o `Fail`: `local::delete`.],
  [`MakeDir`], [un nome; con le directory sopra, `bool`], [`Reply` vuota, o `Fail`: `local::make_dir`, per cui con le directory sopra una che c'è già non è un errore.],
  [`Rename`, `Copy`], [due nomi; per `Copy` ricorsiva, `bool`], [`Reply` con un `u8`, il `Refusal` di `local::rename` e `local::copy`: 0 fatto; 1 la destinazione c'è già; 2 l'origine è una directory e la copia non è ricorsiva; 3 la destinazione è dentro l'origine. Un errore del disco è un `Fail`.],
  [`Locate`], [la partenza, un percorso; i nomi, quanti e i testi; la più alta, `bool`], [`Reply`: `bool`, e la directory se c'è: la più vicina, la partenza compresa, che ha uno dei nomi, o la più alta. La risalita intera in un giro.],
  [`Walk`], [una radice; i nomi delle directory in cui non entra e i suffissi che lascia fuori, quanti e i testi; il massimo dei file, `u64`], [Nel grosso, finita `local::walk_files`: `Part` di al più 512 percorsi relativi, testi; una `Reply` con un `bool`, se si è fermata prima, al limite o per un `Cancel`.],
  [`Index`], [una radice; le `Rules`: le righe, i nomi dei file di ignore, quanti e i testi, il limite, `u64`], [Nel grosso, mentre visita: ogni blocco che `local::walk` mostra, 512 nomi o 20 ms, in `Part` di percorsi relativi scritti con `/`; una `Reply` con un `u8`: 0 completa, 1 al limite, 2 fermata, 3 la radice non è una directory.],
  [`Grep`], [una radice; il pattern, testo; `regexp` e maiuscole ignorate, `bool`; i nomi delle directory in cui non entra; il massimo dei file e quello delle righe, `u64`], [Nel grosso: `Part` di circa 16 KiB, o di ciò che 20 ms hanno trovato, ognuno righe trovate fino alla fine: il percorso relativo, testo; inizio e fine nel testo intero, riga da 1 e colonna da 0, in caratteri, `u64`; la riga, testo; i gruppi, quanti e ognuno `bool` e testo. Una `Reply` con un `bool`, se si è fermata prima. Un pattern che non si compila è un `Fail` `InvalidInput`.],
  [`Spawn`], [il programma, testo; gli argomenti, quanti e i testi; la directory, testo; le variabili, quante e ognuna il nome, testo, e un `bool` con il valore, testo, se si dà invece di togliere; gli errori uniti all'uscita, `bool`; una sessione propria, `bool`, altrimenti un gruppo], [Dal pool: `Reply` con il numero del processo, `u32`, o un `Fail` con il messaggio di `cannot_run`. Poi `Data`, `Eof` ed `Exit` (più sotto).],
  [`Pty`], [il programma, gli argomenti, la directory e le variabili, come per `Spawn`; le colonne e le righe, `u16`], [Dal pool: come per `Spawn`, ma su un pty di quella misura, in una sessione propria e con un canale solo per l'uscita e gli errori.],
  [`Signal`], [il processo, `u32`; il segnale, `u8`: 0 `INT`, 1 `QUIT`, 2 `HUP`, 3 `TERM`, 4 `KILL`], [`Reply` con un `bool`: se c'era a chi mandarlo, al gruppo. Un segnale che non c'è è un `Fail` `InvalidInput`.],
  [`Resize`], [il processo, `u32`; le colonne e le righe, `u16`], [`Reply` con un `bool`: se il processo aveva un pty da ridimensionare. Non uno su pipe, né uno finito.],
  [`Stop`], [il processo, `u32`], [`Reply` vuota: è `stop_process`, `TERM` e `CONT`, e `KILL` dopo `GRACE` contati dall'agente.],
  [`Env`], [niente], [Dal pool: `Reply` con l'ambiente di login, quante variabili e ognuna il nome e il valore, byte.],
  [`Executables`], [niente], [Dal pool: `Reply` con i nomi dei programmi nelle directory del `PATH` di login, quanti e i testi, ordinati e ognuno una volta: `local::executables`.],
  [`Watch`], [un percorso; il timbro che ha, `bool` e timbro se c'è un file; ogni quanto guardarlo, in millisecondi, `u32`, almeno 10], [`Reply` vuota. Poi, con il numero del `Watch`, un `Event` ogni volta che il file non è più come l'ultima volta: un `u8`, 0 nessun file, 1 e il timbro, 2 e il `Failure` che lo nasconde.],
  [`Unwatch`], [il numero del `Watch`, `u32`], [`Reply` vuota; da lì nessun `Event` di quel `Watch`.],
  [`Install`], [su Unix e su Windows: quanti byte, `u64`, e il loro hash, testo; poi i byte, in `Part` dello stesso numero], [Nessuna risposta: il saluto dell'agente nuovo. Un `Fail` se i byte non hanno l'hash detto o non si scrivono, e l'agente vecchio continua.],
)

Lo stato, `Status` di `wire/agent.rs`, è il genere in un `u8` (`FileKind`:
altro, file, directory, link), il timbro e i permessi in un `u32`, i bit di
Unix o, altrove, `0o444` per ciò che è in sola lettura e `0o666` per il resto.
Uno stato che può mancare, `Found`, è un `u8`: 0 per niente, 1 e lo stato, 2 e
un `Failure`. `Stat` segue i link, come `disk::stat`, e assente vuol dire ciò
che vuol dire per lui; `List` no, e un link è un link. Una richiesta
malformata ha un `Fail` `InvalidData`, una che l'agente non serve un `Fail`
`Unsupported`, una risposta più lunga di `MAX_FRAME` un `Fail`
`InvalidInput`; le cornici che l'agente non serve si scartano. Per l'agente
`host::local` ha `status` e `list`, che rispondono con lo `Status` di `wire/`
--- `host/` lo vede, perché gli sta sopra nella mappa --- `machine_name`,
`executables` ed `exec`; `host::disk` ha `open` e `stamp_of`, il timbro di un
file aperto; e `write_checked` prende un percorso qualunque, non solo un
testo.

Le operazioni sui nomi, `Delete`, `Rename`, `Copy` e `MakeDir`, prendono
testi, come le funzioni di `host::local` che chiamano; `make_dir` è nuova,
perché l'editor crea con `create_dir_all` le directory di un file che salva.
`Locate` ripete in cinque righe la risalita di `dominating_directory`
(`editor/locate.rs`), che l'agente non può chiamare: per nome, con
`local::holds`. `Grep` è la ricerca di `grep--scan` (`TreeSearch::run`) senza i
buffer aperti: la stessa visita, `walk_files` con le directory escluse e il
limite dei file; ogni file letto con `local::file_text`, saltato se non si
legge o sembra binario; lo stesso `Pattern::scan`, fino al limite delle
righe. Sulla rete passano solo le righe trovate, e la stessa ricerca dà le
stesse righe: `a_grep_through_the_agent_finds_what_the_local_search_finds`.
`Walk` risponde a visita finita, perché `walk_files` non mostra niente
prima; `Index` mentre visita, con lo `show` di `walk`.

`Cancel`, con il numero di una `Walk`, una `Index` o una `Grep`, alza il flag
della richiesta, che la visita guarda prima di ogni directory e la ricerca
anche prima di ogni file: la risposta finisce come al limite, con ciò che
aveva, e la `Reply` dice che si è fermata. Chi legge tiene i flag per numero,
e a ogni richiesta nuova toglie quelli che nessun thread tiene più, di
richieste finite; un `Cancel` di una richiesta finita, o di un'altra, non fa
nulla. Uno scrittore chiuso ferma la `Index` allo stesso modo.

*I processi.* `Spawn` avvia con `local::spawn`, l'ingresso sempre in una
pipe, e risponde con il numero del processo, `P`: i numeri vanno a passi di
quattro, e `P` ha tre canali, `P` il suo ingresso, `P + 1` l'uscita e `P + 2`
gli errori, se non sono uniti all'uscita. `Pty` apre un `Pty` della misura
data e vi avvia il programma: ingresso e uscita sono il pty, sui canali `P` e
`P + 1`, e il pty resta nel processo, per `Resize`, finché il terzo thread
non l'ha aspettato. La risposta parte prima dei thread
del processo, così nessun suo byte arriva prima del suo numero. `Data` porta
i byte di un canale, `Eof` ne dice la fine, `Window`, con un `u64`, quanti
byte in più l'altra parte può mandarvi; ogni canale comincia con `WINDOW`,
256 KiB.

- *Le uscite.* Un thread per uscita legge al più ciò che la sua finestra
  concede, a pezzi di 16 KiB, e lo manda nell'interattivo, poi il suo `Eof`.
  A finestra chiusa non legge: la pipe si riempie, e il programma aspetta
  finché l'editor non concede.
- *L'ingresso.* Un thread scrive nella pipe ciò che arriva, e dopo ogni
  scrittura concede all'editor altrettanti byte. L'`Eof` dell'editor chiude
  l'ingresso dopo ciò che c'era; una scrittura che fallisce lo chiude e
  scarta il resto.
- *La fine di un processo.* Il terzo thread aspetta la fine delle uscite e
  poi il processo, con `reap`, e manda `Exit`: un `u8`, 0 e il codice
  d'uscita, 1 e il segnale che l'ha finito, un `i32`; 2 e un testo, perché
  non lo si è potuto seguire. `Exit` viene così dopo tutto ciò che il
  processo ha scritto.
- *La fine dell'agente.* Alla fine dell'input, o dopo `SILENCE` senza
  cornici, l'agente manda `TERM` al gruppo di ogni processo, aspetta al più
  `GRACE` che finiscano, manda `KILL` a ciò che resta ed esce: sulla macchina
  remota non restano processi orfani.
  `the_end_of_the_input_kills_a_process_started_before` lo prova con uno
  `sleep`.

*L'ambiente di login* (`agent/environment.rs`). La prima volta che serve ---
il primo `Spawn`, `Env` o `Executables` --- un thread del pool lo chiede a
`$SHELL -l -i -c 'exec AGENTE --print-env'` (o `/bin/sh`), avviata con
`local::spawn` in una sessione propria, con l'ingresso vuoto e le due uscite
in una pipe sola; gli altri aspettano lui. L'agente avviato così chiama
`print_env`, pubblica in `lib.rs`: scrive `RSEDIT-ENV` e un byte nullo, poi
ogni variabile, `NOME=VALORE`, seguita da un byte nullo. Chi legge salta ciò
che viene prima del segno, quello che i profili della shell stampano, e una
variabile può contenere un a capo; `print_env_reads_back_as_the_environment_it_wrote`
lo prova. La shell ha 5 s: se non risponde, o non scrive l'ambiente, l'agente
uccide il suo gruppo, usa quello della sessione e lo dice in una riga sullo
stderr, che l'editor mette nel log. L'ambiente resta per tutta la vita
dell'agente. Ogni `Spawn` riceve, prima delle sue variabili, ciò che porta
l'ambiente della sessione a quello di login: le variabili diverse e quelle
che il login non ha, tolte; delle due, vincono le sue. Una variabile che non
è UTF-8 resta com'è nella sessione. Su Windows non si chiede niente: vale
quello della sessione.

*La sorveglianza.* `agent-watch` dorme fino al primo `Watch` che deve
guardare, o finché un `Watch` o un `Unwatch` non lo sveglia. Guarda con
`disk::try_stamp`, come il watcher dell'editor, a lock lasciato: un disco che
non risponde ferma lui, mai chi aggiunge o toglie. Dopo aver guardato,
riprende il lock, e un `Watch` tolto nel frattempo non manda niente. Ciò che
trova si confronta con ciò che aveva trovato --- all'inizio, il timbro dato
dal `Watch` --- e un errore conta per il suo genere: un errore che dura non
manda un `Event` a ogni giro.
`a_watch_sends_an_event_after_a_write_and_none_without_changes` lo prova con
due file guardati allo stesso intervallo: quello guardato per primo è
guardato ogni volta che lo è l'altro, e così l'`Event` dell'altro arriva solo
dopo un suo giro senza cambiamenti.

*`Install`.* Raccoglie i byte come una `Write`. Arrivati tutti, chi smista ne
controlla l'hash e li scrive con `disk::write_atomically` sull'eseguibile
dell'agente, accanto a lui e poi rinominati: non il pool, perché dopo un
`Install` l'editor non manda nulla fino al saluto, e nessuno aspetta. Il
percorso si prende prima di scrivere, perché su Linux, dopo, l'eseguibile che
gira non ha più un nome. Poi l'agente finisce come alla fine dell'input ---
scrittore svuotato, processi fermati --- ed esegue il nuovo con
`local::exec`, gli stessi argomenti, lo stesso stdin e lo stesso stdout:
`serve_agent` deve averli avuti come input e output. Su Windows, che non ha
`exec`, `run_again` lo avvia e lo aspetta (@remoto-piattaforme).

*L'eseguibile.* `rsedit-agent` è il crate `agent/` del workspace, con
`rsedit_core` come sola dipendenza: un `main` che, con `--print-env`, chiama
`print_env` sul suo stdout, e altrimenti `serve_agent` sul suo stdin e sul suo
stdout. Un errore va sullo stderr, dopo `rsedit-agent: `, e l'uscita è 1.
`the_agent_greets_with_the_hash_of_its_own_executable` lo avvia come lo
avvierà l'editor, con un input che finisce subito, e ne legge il saluto: un
`Hello` numero 0, con l'hash del file che il test calcola da sé, il sistema e
l'architettura.

*La misura.* Con il profilo `release` del workspace --- `opt-level = "s"`, LTO
thin, un'unità di codice, simboli tolti --- l'agente per Linux x86_64, con la
glibc, pesa 2,07 MB (2 071 280 byte), di cui 1,89 MB di codice; con
`panic = "abort"`, 1,96 MB. L'interprete e i moduli Lisp non ci finiscono: il
linker tiene di `rsedit_core` ciò che `serve_agent` e `print_env` chiamano,
con la libreria standard e `regex`.

Otto decisioni:

+ *Lo stesso codice dall'altra parte.* Un file remoto deve scriversi,
  elencarsi e confrontarsi come uno locale: la scrittura che non lascia mai
  un file a metà, il conflitto con il timbro, ciò che conta come assente.
  L'agente chiama quindi `host::local` e `host::disk`, `write_checked`
  compreso, e sta nel crate: il suo comportamento è quello dell'editor per
  costruzione, e un test dell'uno vale per l'altro. Il costo è che `host/` ha
  funzioni che solo l'agente chiama, e che l'agente porta con sé il crate, che
  il linker riduce a ciò che chiama. Scartato: un agente scritto a parte, una
  seconda copia della scrittura sicura e del significato di un timbro, che
  divergerebbe in silenzio.
+ *Tre code, il grosso con una finestra.* Ciò che lo scrittore ha dato
  all'output non si scavalca più, e dietro l'output ci sono la finestra di ssh
  e i buffer di TCP: un `Pong` o la risposta a una `Stat` aspetterebbero
  dietro i megabyte di un file. Lo scrittore tiene quindi tre code, il
  controllo prima e le altre due a turno a pezzi di 16 KiB, e del grosso ha
  in volo al più la sua finestra, misurata dai `Pong` dei suoi `Ping`: una
  cornice di controllo aspetta dietro una finestra, non dietro un file. Il
  costo è un `Ping` ogni quarto di finestra e il suo `Pong`; un editor che
  deve rispondere ai `Ping` dell'agente, sempre; e una banda limitata a 64 KiB
  per giro su una linea lunga, finché la misura non allarga la finestra.
  `a_ping_in_the_middle_of_a_long_read_comes_back_before_its_end` lo prova
  con un file di 8 MiB. Scartato: una coda sola, che mette il controllo dietro
  il file; scrivere il grosso finché la pipe lo prende, che riempie la
  finestra di ssh prima della pipe; una finestra fissa, troppo piccola su una
  linea lunga e troppo grande su una lenta; una conferma per ogni pezzo, una
  cornice in più per 16 KiB.
+ *Fermarsi alla directory seguente.* La visita di un albero grande, o una
  ricerca, tiene un thread del pool finché non finisce, e l'editor che non
  ne vuole più la deve poter fermare. `Cancel` alza un flag che il
  `keep_going` di `walk_files` e di `walk` legge prima di ogni directory ---
  lo stesso punto in cui l'editor ferma le sue con `Stop` --- e la ricerca
  anche tra un file e l'altro. Il costo è che una directory enorme o un file
  grande si finiscono prima di fermarsi, che una `Walk` già visitata manda
  tutti i suoi pezzi, e che i pezzi già in coda arrivano, e l'editor li
  scarta. `a_cancelled_walk_ends_at_the_next_directory` lo prova con il pool
  occupato da quattro letture, perché il `Cancel` arrivi prima della visita.
  Scartato: fermare il thread, che Rust non sa fare senza lasciare a metà ciò
  che tocca; un flag guardato a ogni nome, che non ferma prima di una
  `read_dir` lenta, dove una visita si appende davvero; togliere dalla coda
  del grosso i pezzi di una richiesta fermata, una ricerca nelle code per
  pochi KiB.
+ *Una finestra per canale.* La connessione è un canale solo di ssh, con un
  controllo di flusso solo: un programma remoto che stampa più di quanto un
  modo legge riempirebbe la memoria dell'editor, o, se l'editor smettesse di
  leggere, fermerebbe insieme a lui ogni altro canale e ogni risposta. Ogni
  canale ha quindi una finestra sua, 256 KiB all'inizio: l'agente non legge
  la pipe di un'uscita oltre ciò che l'editor ha concesso, e concede
  sull'ingresso quando ha scritto. Chi aspetta è il programma, come in
  locale davanti a una pipe piena, non l'editor né gli altri canali. Il costo
  è una cornice `Window` ogni tanto nei due versi, un thread fermo per ogni
  uscita che aspetta, e un editor che deve concedere ciò che consuma.
  `a_program_that_prints_more_than_its_window_waits_for_the_client_to_grant`
  lo prova con `dd`: a finestra chiusa l'agente ha mandato 256 KiB e non un
  byte di più, e un `KILL` trova il programma ancora fermo sulla pipe.
  Scartato: affidarsi alla finestra di ssh, che mette megabyte davanti a una
  risposta piccola; la finestra del grosso, che misura la linea e non chi
  legge un canale; leggere tutto e tenerlo nell'agente, che sposta la
  memoria piena dall'altra parte.
+ *L'ambiente di una shell di login, scritto dall'agente.* `sshd` avvia
  l'agente con una shell non interattiva, che non legge `.profile` né
  `.bash_profile`: il `PATH` di un programma remoto non sarebbe quello di un
  terminale, e `cargo` o `npm` non si troverebbero. L'agente chiede quindi
  una volta l'ambiente a una shell di login e interattiva, che riesegue
  l'agente stesso con `--print-env`: ciò che arriva è l'ambiente come un
  processo lo riceve, con byte nulli tra le variabili e un segno davanti. Il
  costo è una shell che parte una volta per agente, fino a 5 s al primo
  processo se i profili sono lenti, e i loro effetti, che sono quelli di un
  terminale; un ambiente fermo a quel momento; un agente che sa stampare il
  suo. Scartato: leggere l'output di `env`, che si rompe su un valore con un
  a capo; leggere i profili a mano, che sono programmi; una shell di login non
  interattiva, che non legge `.bashrc`, dove molti mettono il `PATH`; chiedere
  all'avvio, che ritarda il saluto di ogni connessione.
+ *Un thread che guarda, e manda solo ciò che cambia.* L'editor guarda i suoi
  file ogni `watch-file-interval`; per un file remoto una `Stat` a giro
  costerebbe un giro della rete per file, anche quando niente cambia. L'agente
  tiene quindi i file guardati e il loro ultimo stato, li guarda lui allo
  stesso intervallo, e manda un `Event` solo quando lo stato cambia: mentre
  niente cambia sulla rete non passa niente. Un thread solo, a lock lasciato
  mentre guarda, così un disco che non risponde ferma la sorveglianza e non
  chi smista. Il costo è un thread fermo per un disco appeso, che ferma con sé
  gli altri file guardati; un cambiamento visto un intervallo dopo, come in
  locale; uno che torna come prima tra due sguardi, che non si vede. Scartato:
  un `Watch` nel pool, che terrebbe un thread per file; `inotify`, che non
  vede i dischi di rete e chiede codice per ogni sistema, e resta un
  miglioramento successivo; mandare lo stato a ogni giro, che è la `Stat` di
  prima.
+ *Sostituirsi con `exec`.* Un agente di un'altra compilazione si sostituisce
  nella stessa connessione, senza una seconda autenticazione: il nuovo va
  sopra il vecchio con un temporaneo e una rinomina, e il vecchio lo esegue al
  proprio posto, con lo stesso stdin e lo stesso stdout, dopo aver svuotato
  lo scrittore e fermato i suoi processi. L'editor non manda nulla tra
  `Install` e il saluto nuovo, così niente di ciò che il vecchio ha letto va
  perso. Il costo è che `serve_agent` deve servire lo stdin e lo stdout del
  suo processo, che i thread ancora in volo spariscono a metà, e che su
  Windows il vecchio resta ad aspettare il nuovo; un hash sbagliato, o un file che non si
  scrive, è un `Fail`, e l'agente vecchio resta. Scartato: uscire e farsi
  riavviare dall'editor, che chiede un'altra connessione ssh e un'altra
  password dove non c'è un master; scrivere sopra il file che gira, che
  Linux rifiuta (`ETXTBSY`).
+ *Un crate suo, che dipende solo dal nucleo.* L'agente si copia su ogni
  macchina remota, e si compila per sistemi su cui l'editor non gira: deve
  essere piccolo, e non chiedere ciò che chiede un front-end. È quindi un
  crate del workspace, `agent/`, con `rsedit_core` come sola dipendenza e un
  `main` di poche righe; il resto lo tiene il linker, solo ciò che chiama. Il
  costo è un membro del workspace in più, con il suo `Cargo.toml`, e un
  eseguibile che si costruisce a parte, `-p rsedit-agent`. Scartato: un
  secondo `[[bin]]` del crate `rsedit`, che ne condivide le dipendenze e
  compilerebbe egui e crossterm anche per l'agente, su ogni sistema; un
  `rsedit --agent`, che manderebbe su ogni macchina l'editor intero, molte
  volte più grande.

== La connessione <remoto-connessione>

La connessione è la metà dell'editor: `Connection`, in `host/remote/`, parla
con un agente. `Connection::start` avvia un programma qualunque con
`local::spawn`, con l'ingresso in una pipe e gli errori a parte, e gli parla
sul suo stdin e sul suo stdout; `Connection::over` parla su due pipe già
aperte, ed è ciò che i test usano con l'agente nel loro processo, e ciò su
cui `bootstrap.rs` apre una connessione con ssh (*L'avvio*, sotto). `host/`
non conosce l'editor: chi apre una connessione le passa come si avvia un
thread dedicato --- per l'editor, una chiusura su `spawn_work` che dà al
corpo il suo `Stop` --- e dove va ogni riga degli errori del programma, il
log; `over` prende anche `hangup`, che finisce l'altra parte, e per `start`
è `process::abandon`, il `KILL` al gruppo del programma e l'attesa.
`Host::Remote` ne usa le richieste; ciò che l'editor non usa ancora di una
connessione --- i canali dei processi, tra l'altro --- tiene su `remote`, in
`host/mod.rs`, `#[cfg_attr(not(test), expect(dead_code))]`.

#figure(
  canvas(height: 4.1cm)[
    #node(1.8cm, 1.1cm, 2.8cm, 0.75cm, [`connecting`], fill: paper)
    #node(7.0cm, 1.1cm, 2.4cm, 0.75cm, [`ready`], fill: accent.lighten(85%))
    #node(12.9cm, 1.1cm, 3.0cm, 0.75cm, [`unresponsive`], fill: paper)
    #node(7.0cm, 3.4cm, 4.6cm, 0.75cm, [`lost` o `closed`: finita], fill: paper)

    #carrow((3.2cm, 1.1cm), (5.8cm, 1.1cm), label: [saluto], dy: -0.25cm)
    #carrow((8.2cm, 0.98cm), (11.4cm, 0.98cm), label: [10 s senza nulla, e un'attesa], dy: -0.25cm)
    #carrow((11.4cm, 1.25cm), (8.2cm, 1.25cm), label: [una cornice], dy: 0.25cm)
    #carrow((1.8cm, 1.48cm), (4.7cm, 3.2cm), label: [fine prima del saluto], dx: -0.9cm, dy: 0.2cm)
    #carrow((7.0cm, 1.48cm), (7.0cm, 3.02cm), label: [fine, `close`], dx: 0.95cm)
    #carrow((12.9cm, 1.48cm), (9.3cm, 3.2cm), label: [fine, `close`], dx: 1.0cm, dy: 0.2cm)
  ],
  caption: [
    Gli stati di una connessione. `closed` è una chiusura chiesta: `close`, lo
    `Stop` di uno dei suoi thread, la `Connection` lasciata, l'inattività;
    `lost` tutte le altre fini --- il programma che finisce, una pipe che non
    si legge o non si scrive, una cornice malformata.
  ],
)

I thread sono tre, del WorkManager, con il nome che l'editor dà alla
connessione, `NOME`: `ssh HOST`, con l'host come il prefisso lo scrive, così
che `work-list` li mostri come `ssh dev`, `ssh dev out` e `ssh dev errors`:

- *Chi legge*, `NOME`, legge le cornici e le smista senza aspettare nessuno.
  Il saluto, `Hello`, rende la connessione `ready`; `Part`, `Reply` e `Fail`
  vanno a chi aspetta la richiesta del loro numero, e quelle di una richiesta
  che nessuno aspetta più si scartano; `Data` ed `Eof` vanno al loro canale,
  `Window` alla finestra di un canale verso l'agente; `Exit` ed `Event` a chi
  ascolta il loro numero (`listen`), e restano lì finché qualcuno ascolta.
  Un `Ping` dell'agente ha subito il suo `Pong`, lo stesso numero e lo stesso
  contenuto: l'agente misura così la sua finestra del grosso, e senza `Pong`
  la chiuderebbe. Il `Pong` di un `Ping` dell'editor misura il ritardo,
  `delay`.
- *Chi scrive*, `NOME out`, tiene tre code: il controllo --- le richieste,
  `Window`, `Ping`, `Pong`, `Cancel` --- l'interattivo, i `Data` e gli `Eof`
  dei processi, e il grosso, i `Part` di una richiesta lunga. Prende il
  controllo prima, poi le altre due a turno, una cornice per volta, e una
  cornice è al più un pezzo di 16 KiB (`PIECE`). Non scrive niente prima del
  saluto: ciò che si chiede mentre la connessione si apre aspetta in coda. Le
  cornici passano da un `BufWriter`, svuotato quando non c'è altro da
  scrivere. Del grosso non tiene, per ora, una finestra misurata come quella
  dell'agente: ciò che l'editor manda di grosso sono i file che salva.
- *Gli errori*, `NOME errors`, legge lo stderr del programma a righe: ognuna
  va al log, e le ultime dieci restano, `errors`, per dire perché una
  connessione non si è aperta.

Ognuno registra con `Stop::on_cancel` la fine della connessione, `closed`,
che uccide il programma: le pipe si chiudono, e le letture bloccate tornano.
`stop-worker` con il nome di uno dei tre, e `shutdown` all'uscita, li fermano
così come ogni altro thread. Chi legge e chi scrive passano da un `Counted`,
che somma i byte letti e scritti, `bytes`, senza lock.

*Le richieste.* `request` scrive l'operazione e i suoi argomenti, dà un numero
che nessuna richiesta in volo ha --- da 1, mai lo 0 del saluto --- e mette la
richiesta nel controllo; risponde con una `Pending`, che riceve le cornici del
suo numero su un canale `mpsc` suo. Più richieste sono in volo insieme, e
l'agente risponde nell'ordine in cui finisce. `Pending::next` dà il `Part` o
la `Reply` che viene, fino a una scadenza; un `Fail` è
`RemoteError::Failed`, con il `Failure` dell'agente. `wait` raccoglie
l'intera risposta, `Answer`: i `Part` in ordine e la `Reply`. `call` è
`request` e `wait` con una scadenza; `part` taglia i byte di una `Write` o di
un `Install` in `Part` di un pezzo, nel grosso, dove seguono la richiesta che
è uscita prima di loro. Una `Pending` lasciata prima della fine manda un
`Cancel`, e ciò che arriva dopo della sua risposta si scarta.

*Il battito e il silenzio.* Lo scrittore, quando non ha niente da scrivere,
manda un `Ping` dopo 5 s (`HEARTBEAT`) in cui non è uscito niente, se non ce
n'è già uno in volo; `ping` ne manda uno subito e ne aspetta il `Pong`. Se
per 10 s (`QUIET`) non arriva nessuna cornice mentre qualcosa aspetta --- una
richiesta, o il `Pong` di un `Ping` --- la connessione diventa
`unresponsive`, e ogni richiesta in volo riceve `RemoteError::Unresponsive`:
`call` fallisce subito, e ogni `call` dopo fallisce prima di mandare; chi usa
`next` può continuare ad aspettare. La prima cornice che arriva la rimette
`ready`. Lo scrittore dorme fino al prossimo `Ping` o al prossimo controllo
del silenzio, non oltre: nessun thread in più fa da orologio.

*L'inattività.* Una connessione è inusata quando non ha richieste in volo,
nessuno ascolta l'`Exit` di un processo o gli `Event` di una sorveglianza,
nessun canale ha ancora da dare e nessuno scrive su un canale. `used` è
l'ultima volta in cui era usata: lo segnano `request`, il saluto, ogni
cornice che arriva mentre è usata --- la risposta, l'`Exit` --- e il battito
che la trova usata. `close_when_unused` le dà un tempo, `idle`; senza, come
per ogni `over`, non si chiude mai. Lo scrittore, nel battito, la chiude
`closed` quando è inusata da `idle`, e il log lo dice; dorme al più fino a
quel momento. `bootstrap::connect` le dà `remote-idle-timeout`, letto con le
altre impostazioni a ogni apertura: 600 s, nil mai; e allo stesso modo
`remote-timeout`, `Connection::timeout`, e la sua memoria, `Cache`, con
`remote-cache-ttl` (@remoto-file). La connessione resta nel
compartimento, finita, e la prossima operazione la riapre. `processes` conta
chi ascolta un `Exit`.

*La fine.* Quando l'input finisce o non si legge, una scrittura fallisce o
una cornice è malformata, la connessione è `lost`: ogni richiesta in volo
riceve `RemoteError::Lost`, e così ogni richiesta dopo; le code si svuotano;
chi legge un canale ne ha i byte arrivati e poi un errore
`ConnectionAborted`; chi ascolta un numero vede il canale chiuso; e `hangup`
è chiamato, una volta. `close`, lo `Stop` di un thread e una `Connection`
lasciata fanno lo stesso con `closed` e `RemoteError::Closed`. Per due pipe,
è chi scrive che, uscendo, chiude l'input dell'altra parte.

*I canali* (`channel.rs`). `reader(canale)` dà un `ChannelReader`, l'uscita o
gli errori di un processo come un `Read`: una lettura aspetta dei byte, e
risponde 0 dopo l'`Eof`. I byte letti si concedono di nuovo all'agente con un
`Window`, un quarto della finestra (64 KiB) per volta: chi legge a pezzi
piccoli non manda una cornice per lettura, e l'agente ha sempre almeno tre
quarti della sua finestra. Chi non legge non concede, e l'agente, a finestra
chiusa, smette di leggere la pipe del programma, che aspetta: come in locale
davanti a una pipe piena. I byte di un canale che arrivano prima del suo
lettore si tengono --- arrivano subito dopo la risposta a `Spawn` --- e un
lettore lasciato prima della fine scarta ciò che ha e ciò che arriva, e lo
concede di nuovo, perché il programma non resti fermo per nessuno.
`wait_for` aspetta che ci siano dei byte senza leggerli. `writer(canale)` dà
un `ChannelWriter`, l'ingresso di un processo come un `Write`: manda al più
un pezzo e al più ciò che l'agente ha concesso --- 256 KiB all'inizio, poi i
suoi `Window` --- e altrimenti aspetta; `close`, o lasciarlo, manda l'`Eof`.

Ciò che si dice a ssh è in `wire/ssh.rs`, che non conosce l'editor e serve
alla connessione verso un agente come al ponte dello schermo
(@remoto-schermo). `ssh_arguments` compone la riga: `-T`, `-e none`,
`ControlMaster=no`, `ClearAllForwardings=yes`, `ForwardX11=no`, `ForwardAgent=no` e il battito di
`ServerAliveInterval`, poi `BatchMode=yes` dove nessuno può rispondere,
l'utente e la porta di `SshHost` --- `[UTENTE@]HOST[#PORTA]`, che rifiuta un
nome che comincia con `-`, perché ssh lo leggerebbe come un'opzione --- le
opzioni dell'utente, l'host e il comando. Ognuna ha un perché: con `-T` il
canale è un tubo di byte (un MiB casuale e i 256 valori di un byte tornano
identici); con `-e none` un `~.` nei dati non chiude la connessione;
`ControlMaster=no` usa il master che l'utente ha già aperto, 11 ms invece di
200 per aprire una sessione, e non ne diventa uno, così chiudere l'editor non
chiude le sessioni dell'utente; `ClearAllForwardings=yes` lascia gli inoltri
di `~/.ssh/config` alla sessione di chi lavora, dove qui fallirebbero con le
porte già prese; `ForwardX11=no` e `ForwardAgent=no` non portano di là né
lo schermo né l'agente delle chiavi (@remoto-sicurezza); e il battito chiude una connessione muta dopo 45 s invece
che dopo le due ore di TCP. `script` scrive lo script POSIX, su
una riga, che `sh_c` mette tra apici per una shell di login che può non essere
`sh`: esegue il primo dei programmi che gli si nominano che sia un eseguibile,
o la copia nella directory della versione; se non c'è scrive
`RSEDIT-NEED SISTEMA MACCHINA`, legge una riga con la lunghezza e poi quei
byte con `dd bs=1`, li tiene con un temporaneo e `mv` e li esegue, o scrive
`RSEDIT-FAILED`; `agent_script(VERSIONE)` è quello dell'agente, che esegue
solo la copia in `${XDG_CACHE_HOME:-$HOME/.cache}/rsedit/agent/VERSIONE/`, e
`agent_script_in(DIRECTORY, VERSIONE)` lo stesso con `DIRECTORY` al posto
della cache: una directory della macchina, tra apici per `sh`, con un `~`
iniziale che diventa `"$HOME"`, per una home montata `noexec`, da cui un
programma non parte. La sceglie `remote-host-agent-directories`, una lista
`(HOST . DIRECTORY)` accanto a `remote-host-systems`, che le `Settings`
leggono in `agent_directories`; la struttura sotto, `rsedit/agent/VERSIONE/`,
è la stessa, e l'agente vi toglie le versioni vecchie come nella cache
(@remoto-agente). Su Windows l'agente resta in `%LOCALAPPDATA%`: la home lì
non ha un `noexec`.
`config_arguments` compone `ssh -G`, con l'utente, la porta e le opzioni, e
`read_config` legge `user`, `hostname` e `port` di ciò che stampa.
`send_program` manda la lunghezza e i byte. `read_greeting`
legge un byte per volta fino a una di quelle righe o all'intestazione del
saluto, ovunque cominci: il testo non ha byte nulli, e l'intestazione del
saluto, in entrambi i protocolli, finisce con l'ultimo byte della lunghezza,
nullo, il tipo 1 e il numero 0. Ciò che viene prima, fino a 64 KiB, è ciò che
la shell di login ha stampato, e si scarta; `Need` porta il sistema e
l'architettura come li nomina `std::env::consts`, `Darwin` `macos` e `arm64`
`aarch64`. `ssh_tests` prova gli argomenti; lo script con `sh -c` e un rsedit
finto nel `PATH`, che riceve `--attach-stdio NOME`; senza, `RSEDIT-NEED`, la
copia con `dd` e l'`exec`, con ciò che segue intatto; il saluto dopo il
testo; e, con `RSEDIT_SSH_TEST_HOST`, un ssh vero che restituisce ogni byte.

*L'avvio* (`bootstrap.rs`). Per un nome remoto `host_of` chiede la
connessione del prefisso a `EditorState::connection`, che dà quella che c'è,
se non è finita, e se no la apre e la registra, sotto il lock di scrittura
del compartimento, senza aspettarla; un prefisso che non nomina una macchina,
come `/ssh:-x:`, lascia il nome locale. `bootstrap::connect` crea la
`Connection` con `over` su tre estremi che ancora non hanno un processo:
l'ingresso del thread `NOME` apre la connessione alla sua prima lettura, sul
thread della connessione e mai su quello dei comandi; l'uscita e gli errori
aspettano su un canale `mpsc` lo stdin e lo stderr di ssh, che l'apertura
consegna. Lo scrittore non scrive niente prima del saluto, e non aspetta
quindi mai uno stdin che non c'è. L'apertura:

+ avvia `ssh -G` e tiene la terna che stampa come `Connection::machine`: è
  ciò che il controllo «già visitato» confronterà. Se ssh non la dice, il
  log lo dice, e si continua;
+ avvia ssh con `ssh_arguments` e `sh_c(agent_script(VERSIONE))`, o
  `agent_script_in` per una macchina con una directory sua, dalla home,
  in una sessione propria (`Leads::Session`), e passa subito lo stderr al
  thread `NOME errors`;
+ legge con `read_greeting`. Il testo che viene prima va al log, dopo un
  avviso che nomina `~/.bashrc`; a `RSEDIT-NEED` cerca l'agente del sistema
  e lo manda con `send_program`, una volta; `RSEDIT-FAILED`, la fine di ssh
  e 64 KiB di testo senza saluto chiudono;
+ legge la cornice del saluto. Se l'editor ha l'agente per il sistema e
  l'architettura del saluto e l'hash è un altro, scrive `Install`, con il
  numero 1, e i `Part` dell'agente, risponde ai `Ping` e legge fino al saluto
  dell'agente nuovo, che deve avere l'hash mandato; un `Fail` chiude. Senza
  un agente qui per quel sistema, quello di là resta;
+ consegna lo stdin allo scrittore, e dà a chi legge la cornice del saluto,
  riscritta, seguita dallo stdout di ssh: la `Connection` vede un saluto
  solo, quello buono, e diventa `ready`.

L'agente di `SISTEMA-ARCH`, che per ogni Mac è `macos-universal`
(@remoto-piattaforme), si cerca tra quelli che l'eseguibile porta
(@remoto-distribuzione), poi in `remote-agent-directory`, sotto
`SISTEMA-ARCH/rsedit-agent`, e poi, per il sistema dell'editor, accanto
all'eseguibile; il suo hash è l'FNV-1a che l'agente dice di sé. Se non c'è,
il log nomina sistema e architettura e il `cargo build` che lo costruisce, e
la connessione è `lost`, come per ogni apertura fallita, che il log spiega
tranne quando è una chiusura chiesta. `hangup` segna la fine e uccide il
programma dell'apertura, `ssh -G` o ssh: un programma avviato dopo una fine
la vede, e muore subito. `remote-ssh-program`, `remote-ssh-options` e
`remote-agent-directory` li legge a ogni apertura, prima di ogni lock, una
funzione che `create_global_env` dà al compartimento con l'ambiente, perché
`host_of` non lo ha. `remote-connect` chiede la connessione del nome e, se si
sta aprendo e c'è una callback, avvia un thread `remote-connect-N` che
aspetta il saluto a fette di 100 ms guardando il suo `Stop`, e deve la
callback, con t o nil (@callback-dovute). `remote-connections` elenca le
connessioni del compartimento, finite comprese, in ordine di prefisso:
prefisso, stato, ritardo, byte letti e scritti, processi; `remote-disconnect`
chiude quella aperta di un nome. `remote.lisp` ne fa `remote-list`, un buffer
a una riga per connessione sotto un'intestazione, come `buffer-list`: `d`
chiude quella della riga, `g` ridisegna.

`remote_tests` usa un falso ssh scritto dal test, che a `-G` stampa una
terna e se no esegue l'ultimo argomento con `sh -c`, con `HOME` e
`XDG_CACHE_HOME` suoi, e l'agente vero della directory di target dei test,
sopra `deps/` (senza, i test dicono di essersi saltati). La prima
connessione manda l'agente con `dd` --- decine di MB di un agente di debug,
una ventina di secondi --- e la seconda lo trova; un agente con dei byte in
più in coda, lo stesso codice con un altro hash, prende il posto di quello
tenuto con `Install`; ciò che un `.bashrc` stampa prima finisce nel log,
dopo l'avviso; un programma che non parte lo dice; `remote-connect`
richiama, subito per una connessione aperta e per un nome locale. Con un
agente servito nel processo del test, su due pipe, e i thread dell'editor:
una connessione con un `idle` di 200 ms resta aperta mentre un `sleep` di
0,6 s gira, e si chiude `closed` dopo la sua fine; `remote-disconnect` la
chiude, e una seconda volta risponde nil; `stop-worker "ssh dev"` la chiude;
`remote-list` la mostra `ready`, e `d` la fa `closed`.

`connection_tests` serve l'agente in un thread del test, su due pipe, e lo
uccide chiudendone l'output. Cento `Stat` sono in volo insieme, e ognuna ha
la sua risposta, aspettate dall'ultima. Un file di 16 MiB si scrive in `Part`
e si rilegge intero, quattro volte la finestra più larga dell'agente: la
connessione ha risposto ai suoi `Ping`; a metà lettura, un `ping` ha il suo
`Pong`. Un `dd` che scrive 448 KiB su un canale che nessuno legge si ferma a
256 KiB, non un byte di più, e non finisce finché il canale non è letto; un
`cat` restituisce 1 MiB scritto e letto da due thread, oltre le due finestre.
Un agente ucciso dà `Lost` a una `Write` che aspetta i suoi byte, a un
lettore di canale e a chi chiede dopo. Un programma che non è un agente finisce
`lost`, con il suo stderr nel log e in `errors`.

Sette decisioni:

+ *Le funzioni dell'editor, passate.* I thread di una connessione devono
  essere del WorkManager: `work-list` li mostra, `stop-worker` e `shutdown` li
  fermano. Ma `host/` non nomina l'editor, e `layering_tests` lo controlla.
  Chi apre una connessione le passa quindi come avviare un thread, una
  funzione che prende un nome e un corpo con il suo `Stop`, e dove va il log.
  Il costo è una chiusura da scrivere a ogni apertura, e un test che avvia i
  thread da sé. Scartato: chiamare `spawn_work` da `host/`, che nominerebbe
  `EditorState`; dei thread nudi, che `work-list` non vede e `shutdown` non
  ferma.
+ *L'inattività, nel battito.* Una connessione dimenticata tiene un ssh e un
  agente vivi per giorni, e una connessione chiusa mentre un processo gira ne
  perde l'uscita. Lo scrittore, che si sveglia già per il battito, guarda se
  qualcosa la usa --- richieste, ascolti, canali --- e la chiude dopo
  `remote-idle-timeout` senza uso; la riapre la prossima operazione. Il costo
  è un giro su ascolti e canali a ogni battito e a ogni cornice che arriva
  mentre la connessione è usata, e una riapertura, con la sua eventuale
  password, dopo una pausa lunga. Scartato: un orologio per connessione in
  un thread suo; contare solo le richieste, che chiuderebbe una shell ferma.
+ *Un canale per richiesta.* Le richieste in volo sono molte, e chi legge non
  deve aspettare nessuno: un `Ping` dell'agente ha il suo `Pong` anche mentre
  una risposta lunga arriva e nessuno la legge. Ogni richiesta ha quindi un
  canale `mpsc` suo, e chi legge consegna e passa oltre. Il costo è una
  risposta tenuta in memoria finché non la si legge, e una `Pending` che,
  lasciata, deve togliersi e mandare un `Cancel`. Scartato: una richiesta per
  volta, che somma i giri della rete; una coda comune guardata da tutti, che
  sveglia tutti a ogni cornice.
+ *Il silenzio avvisa, non annulla.* Una rete che tace non chiude le pipe, e
  ciò che aspetta aspetterebbe fino alla sua scadenza, il thread dei comandi
  compreso. L'agente risponde ai `Ping` anche mentre lavora, così il silenzio
  è della linea, non di un'operazione lunga. Lo scrittore, che si sveglia
  comunque per il battito, segna la connessione `unresponsive` dopo 10 s
  senza cornici con qualcosa in attesa, e lo dice a ogni richiesta in volo:
  una chiamata sincrona fallisce subito, una che può aspettare aspetta. Il
  costo è fino a 10 s prima di accorgersene, e una chiamata abbandonata la cui
  risposta sarebbe arrivata. Scartato: far fallire ogni richiesta, che perde
  le lunghe quando la linea torna; un thread di più per l'orologio.
+ *Concedere a quarti.* Un modo che legge la shell a righe leggerebbe poche
  decine di byte per volta, e una concessione per lettura sarebbe una cornice
  per riga. `ChannelReader` concede dopo 64 KiB letti: ciò che non ha concesso
  è meno di un quarto della finestra, e l'agente non si ferma mai per lui. Il
  costo è che fino a 64 KiB letti restano non concessi a lungo, senza danno.
  Scartato: concedere a ogni lettura; concedere quando non resta niente da
  leggere, che con un programma veloce concede raramente e a scatti.
+ *OpenSSH del sistema.* Chi lavora su un'altra macchina ha già chiavi,
  `ssh-agent`, `ProxyJump`, master e regole in `~/.ssh/config`, e la
  connessione deve passare da lì come passa il suo terminale. La connessione
  è quindi il programma `ssh` del sistema, in un processo, con le sole
  opzioni che le servono --- nessun terminale, nessun escape, il master
  dell'utente usato e nessuno creato, nessun inoltro, il battito --- e
  `remote-ssh-program` e `remote-ssh-options` per il resto; `ssh -G` dice
  quale macchina un nome raggiunge, con le stesse regole. Il costo è un
  processo per connessione, un programma che deve esserci, e domande che
  ssh, senza terminale, fa attraverso l'editor (@remoto-askpass). Scartato:
  una libreria SSH
  nel processo, che rifarebbe a metà la configurazione dell'utente e
  porterebbe la crittografia nell'editor; `ControlMaster=auto`, che
  lascerebbe un master dell'editor tra le sessioni dell'utente.
+ *L'installazione in una connessione.* La prima volta l'agente non c'è, e
  chiederlo su una seconda connessione chiederebbe una seconda
  autenticazione, e una seconda password dove non c'è un master. Lo script
  dice `RSEDIT-NEED`, l'editor manda la lunghezza e i byte sulla stessa
  connessione e `dd bs=1` legge esattamente quelli; un agente di un'altra
  build si sostituisce con `Install`, ancora lì; e tutto succede sul thread
  della connessione prima della prima cornice, così che la `Connection` veda
  un saluto solo e non conosca l'installazione. Il costo è un byte per
  chiamata, 1,5 MB in 0,7 s una volta per versione e per host (un agente di
  debug, nei test, una ventina di secondi), e un'uscita e degli errori che
  aspettano le pipe di ssh su un canale. Scartato: `scp` dell'agente prima,
  che è la seconda connessione; aprire ssh sul thread dei comandi, che
  aspetterebbe la rete; insegnare a chi legge le cornici un'installazione
  che succede una volta per versione; `head -c` al posto di `dd bs=1`, che
  non è POSIX e, dove legge con lo stdio, come sui BSD, può prendere dalla
  pipe più di quanto scrive, e portare via l'inizio del protocollo.

== Le domande di ssh <remoto-askpass>

ssh chiede la password, la passphrase di una chiave, un codice monouso, e la
prima volta se fidarsi della chiave di un host. Senza terminale le chiede al
programma di `SSH_ASKPASS`, con la domanda nel primo argomento, e legge la
risposta dal suo stdout; quel programma è l'eseguibile dell'editor, e la
domanda arriva al prompt (`host/remote/askpass.rs`).

#canvas(height: 6.4cm)[
  #lane(1.5cm, 0cm, 6.3cm, [`ssh`], w: 2.0cm)
  #lane(5.4cm, 0cm, 6.3cm, [`rsedit` (askpass)], w: 3.0cm)
  #lane(9.6cm, 0cm, 6.3cm, [thread `askpass`], fill: accent.lighten(85%), w: 2.8cm)
  #lane(13.9cm, 0cm, 6.3cm, [thread dei comandi], fill: accent.lighten(85%), w: 3.2cm)

  #msg(1.5cm, 5.4cm, 1.25cm, [la domanda in `argv[1]`])
  #msg(5.4cm, 9.6cm, 1.85cm, [macchina, genere, domanda])
  #msg(9.6cm, 13.9cm, 2.45cm, [callback dovuta])
  #self-msg(13.9cm, 2.8cm, [`read-passwd` o `yes-or-no`], reach: 0.45cm)
  #msg(13.9cm, 9.6cm, 3.75cm, [i byte del `Secret`], dash: "dashed")
  #msg(9.6cm, 5.4cm, 4.35cm, [1 e i byte, o 0], dash: "dashed")
  #msg(5.4cm, 1.5cm, 4.95cm, [stdout, uscita 0 o 1], dash: "dashed")
  #seq-note(5.0cm, 5.45cm)[il segreto non diventa una stringa Lisp; l'helper non tocca lo stdin]
]

- *L'helper.* `main` chiama `askpass_helper` prima di ogni altra cosa: con
  `RSEDIT_ASKPASS`, il percorso del socket, l'eseguibile si connette, scrive
  la macchina (`RSEDIT_ASKPASS_FOR`, `UTENTE@HOST` come `ssh -G` la nomina),
  `SSH_ASKPASS_PROMPT` e la domanda, separate da un byte nullo, chiude la
  scrittura e legge fino alla fine: `1` e la risposta, che stampa con un a
  capo, uscendo con 0; `0`, o niente, ed esce con 1, e ssh prova un altro
  metodo o si arrende. Non legge lo stdin, che è la pipe del protocollo.
- *Il socket* è un `UnixListener`, `askpass-PID`, nella directory di
  esecuzione (@directory), dell'utente soltanto. `Bridge::start` lo apre al
  posto di uno lasciato da un processo dello stesso numero, e avvia il
  thread dedicato `askpass`, che accetta, legge la domanda con una scadenza
  di 5 s e la passa a chi l'ha avviato; il suo `Stop` si connette al socket
  per svegliare `accept`, e il thread, uscendo, lo toglie. `host/` non
  conosce l'editor: come per la connessione, `EditorState::connection` gli
  passa come avviare il thread e che cosa fare di una domanda, e lo avvia
  alla prima connessione che non è in `remote-batch`; il percorso sta nel
  compartimento delle connessioni, e va nelle `Settings`.
- *Su Windows* non c'è directory di esecuzione, e il socket è una named pipe,
  `\\.\pipe\rsedit-askpass-PID-NONCE`, fatta con le chiamate del sistema
  scritte a mano, come altrove nell'editor (il modulo `pipe` di
  `askpass.rs`). Il `NONCE` viene dalle chiavi casuali di `RandomState`; la
  prima istanza ha `FILE_FLAG_FIRST_PIPE_INSTANCE`, così una pipe con quel
  nome che fosse già di altri fa fallire `Bridge::start` invece di ricevere
  le domande; il descrittore di sicurezza, `D:P(A;;GA;;;OW)`, dà tutto al
  proprietario e niente agli altri, nemmeno la lettura che il DACL
  predefinito dà a tutti; `PIPE_REJECT_REMOTE_CLIENTS` tiene fuori le altre
  macchine. La pipe è a messaggi: l'helper non può chiudere la sola
  scrittura, e la domanda è un messaggio, letto in una volta (al più
  64 KiB). Prima di passare la domanda, il thread crea l'istanza successiva,
  così il nome ha sempre un'istanza; un helper che le trova tutte occupate
  (`ERROR_PIPE_BUSY`) riprova per 5 s. La risposta torna sull'istanza della
  domanda, che chiudendosi aspetta con `FlushFileBuffers` che l'helper
  l'abbia letta. La domanda si legge senza scadenza: solo i programmi
  dell'utente aprono la pipe, e l'helper scrive subito. Il `Stop` sveglia
  `ConnectNamedPipe` aprendo la pipe, come su Unix si connette al socket;
  la pipe sparisce con la sua ultima istanza.
- *Il genere.* OpenSSH 9.6 non imposta `SSH_ASKPASS_PROMPT` né per la chiave
  di un host né per la password; la mette a `confirm` per una conferma e a
  `none` per un avviso. `classify` guarda quindi il testo: una domanda che
  finisce con `(yes/no/[fingerprint])?`, o che comincia con
  `Please type 'yes', 'no' or the fingerprint`, o una `confirm`, è un sì o
  no (`Kind::YesNo`); `none` è un messaggio; il resto è un segreto.
- *La domanda.* `Question` tiene la macchina, il testo, il genere e la via
  di ritorno; lasciata senza risposta, rifiuta. Il thread `askpass` deve
  una callback, `ssh_question`, una funzione nativa che tiene la domanda.
  Sul thread dei comandi un segreto apre `read-passwd` con una `Request`
  la cui risposta è `Answer::Reply`: i byte del `Secret` vanno al socket, e
  chiudere il prompt rifiuta. Un sì o no è `yes-or-no`, con la domanda
  intera, impronta compresa: sì risponde `yes`, no rifiuta. Un messaggio va
  nell'area dell'eco, con una risposta vuota.
- *Un prompt già aperto.* Se c'è un prompt, o una domanda a un tasto, un
  messaggio dice quale macchina chiede, e un thread `askpass-wait-N` guarda
  ogni 100 ms finché si chiude, poi deve di nuovo la callback. `sshd` dà
  120 s per entrare (`LoginGraceTime`).
- *La cache.* La `PasswordCache`, con la chiave `ssh:UTENTE@HOST` e
  `password-cache-expiry`: solo le domande che finiscono con `password: `,
  mai passphrase o codici. Una domanda la cui risposta è in cache non apre
  il prompt.
- *ssh.* Le opzioni di ogni connessione hanno `ForwardX11=no`; l'apertura dà
  a ssh `SSH_ASKPASS`, l'eseguibile, `SSH_ASKPASS_REQUIRE=force`,
  `RSEDIT_ASKPASS`, `RSEDIT_ASKPASS_FOR`, e un `DISPLAY` che non nomina
  niente se manca: un OpenSSH prima della 8.4 usa il programma solo con un
  `DISPLAY`. `remote-batch` dà `BatchMode=yes` e nessuna di queste.

`askpass_tests` apre il socket in una directory `0700` del test e fa le
domande come l'helper: la risposta data dal test torna, un rifiuto e una
domanda lasciata danno nessuna risposta, e il `Stop` toglie il socket.
Classifica i testi di OpenSSH 9.6; la chiave della cache c'è per una
password e non per passphrase e codici. Con un editor vero, e una via di
ritorno in memoria: una password scritta al prompt torna e resta in cache, e
la seconda domanda della stessa macchina non apre il prompt; passphrase e
codici tornano e la cache resta vuota; chiudere il prompt rifiuta; la chiave
di un host passa da `yes-or-no`, e un avviso dall'area dell'eco; con un
altro prompt aperto la domanda aspetta che si chiuda.

Una decisione:

+ *askpass, non un terminale.* ssh fa le sue domande a un terminale, o al
  programma di `SSH_ASKPASS`; l'editor non dà a ssh un terminale, e le
  domande devono arrivare al prompt dell'editor, dove una password non si
  vede e non diventa una stringa Lisp. Il programma è l'editor stesso, che
  parla con il processo che ha avviato ssh su un socket della directory di
  esecuzione, e il genere della domanda si riconosce dal testo. Il costo è
  un processo per domanda, un socket da tenere, e una classificazione che
  dipende dai testi di OpenSSH. Scartato: uno pseudoterminale per ssh, che
  chiederebbe `openpty` o ConPTY, e di leggere le domande in un flusso pieno
  di sequenze del terminale, dove `SSH_ASKPASS` ne dà una per volta, come
  argomento; `BatchMode` e basta, con cui chi usa una password non potrebbe
  connettersi; il programma askpass del sistema, una finestra che non c'è in
  un terminale né su una macchina senza grafica.

== I file <remoto-file>

Un file remoto si apre, si rilegge, si legge, si salva e si copia con le
primitive di sempre, attraverso `host_of` e `Host` (@smistamento). Cambia ciò
che succede quando
l'host non ha ancora risposto, che cosa vuol dire `~`, e quando due nomi sono
lo stesso file.

*Aprire.* `find-file-async` (`primitives/file_io.rs`) chiede a `host_of`
l'host del nome, che apre la connessione se non c'è. Se la connessione non ha
ancora il saluto, il thread dei comandi non la aspetta:
`EditorState::after_connection` (`editor/file_io.rs`) avvia un thread
`remote-connect-file-N` che aspetta il saluto a fette di 100 ms guardando il
suo `Stop`, come quello di `remote-connect` (@remoto-connessione), e mette fra
gli esiti dei file una chiusura che `tick` esegue sul thread dei comandi, con
il saluto o con l'errore. L'attesa non tiene una corsia. Nel seguito `open` fa
ciò che `find-file-async` fa per un file locale: la `Read` in una corsia, e il
buffer creato quando la lettura è finita. Chi ha chiesto (`Asked`: la finestra
che aveva il fuoco, il buffer che mostrava e la sua versione) è preso alla
richiesta, e il buffer letto si mostra solo se niente è cambiato da allora,
anche dopo una password. Una connessione che non si apre dice `Cannot open`,
con il motivo, e chiama AFTER con nil. `revert-buffer-async` (`start_revert`)
aspetta allo stesso modo e rilegge nel seguito, dove la versione del buffer
si ricontrolla come per ogni lettura.

*Le primitive sincrone non aspettano.* `find-file`, `revert-buffer` e
`read-file-to-string` chiedono l'host a `files::connected_host`, che risponde
l'host e il percorso quando la connessione ha il saluto, e altrimenti un
errore che dice che il prefisso si sta connettendo: la connessione intanto si
apre, e la primitiva fallisce subito.

*La home.* `~`, e un percorso remoto non assoluto, si leggono dalla home del
saluto, `Hello::home`: `files::at_home` fa di `/ssh:dev:~/x` e di
`/ssh:dev:x` `/ssh:dev:/home/leo/x`, e di `/ssh:dev:` `/ssh:dev:/home/leo`.
Lo chiama `connected_host`, prima che il nome diventi quello di un buffer o
entri nel controllo «già visitato», che vedono così sempre la forma assoluta.
Prima del saluto il nome resta com'è: `expand_path_in` non conosce la home di
un altro host. `with_short_path` scrive nei messaggi la home remota come `~`
dopo il prefisso, `/ssh:dev:~/x`, mai con la home locale, e confronta i nomi
remoti con le regole POSIX (`remote_short_path`).

*Già visitato.* `files::same_file` dice se due nomi sono lo stesso file:
uguali, o remoti con lo stesso percorso e prefissi le cui connessioni hanno
la stessa terna di `ssh -G` (`Connection::machine`). La usano
`buffer_name_for`, per `find-file`, e `visiting`, per `find-file-async`: lo
stesso file sotto due alias è un buffer solo, quello aperto per primo, che
tiene il suo nome. Un prefisso senza connessione, o senza terna, si confronta
solo per nome.

*Le corsie per host.* Ogni prenotazione di `editor/file_io.rs` (`Pending`)
tiene la macchina del suo lavoro, `host_of_key`: il prefisso, per una chiave
`file:NOME` di un nome remoto, e nessuna per le altre, che sono di questa
macchina. Il limite di una corsia (@file-su-disco) conta ogni macchina per sé,
in `start_file_io` come in `reserve_file_write`.

*Salvare.* `save-buffer`, `write-file` e le varianti asincrone scrivono con
`Host::write_checked`, che per un host remoto manda una `Write`: il timbro
atteso, la lunghezza e i byte in `Part` nella coda del grosso. I controlli e
il rename li fa l'agente, con l'orologio della sua macchina, e il conflitto è
quello di un file locale; la copia di recupero si fa prima, su questa
macchina. Il timbro atteso è quello che l'agente ha dato, tornato a lui
uguale fino al nanosecondo: `FileStamp` tiene l'istante come `FileTime`
(@remoto-protocollo) e non come `SystemTime`, che su Windows conta in decimi
di microsecondo. Un editor su Windows toglierebbe altrimenti le ultime due
cifre al timbro di un file su Linux, l'agente troverebbe ogni volta un altro
timbro, e ogni salvataggio, confermato o no, sarebbe un conflitto. Le
sincrone chiedono l'host a `connected_host`, e su un host che si
connette falliscono subito. `save_named`, che serve `save-buffer-async` e
`write-file-async`, aspetta il saluto con `after_connection`, come
`find-file-async`, e nel seguito si richiama: il `~` di una destinazione si
legge allora dalla home, prima dei controlli «già visitato». Una `Write` già
mandata la cui connessione cade, o la cui risposta non arriva, è
`WriteFailure::Uncertain`: il buffer resta modificato e la sua copia di
recupero resta, anche quella di un buffer senza file.

*Le domande sincrone.* `file-exists-p`, `file-directory-p`, `cd`,
`list-dir` e il completamento chiedono a `host_of` e poi a `Host`, senza
`connected_host`: per un host remoto sono le funzioni `status` (`Stat`),
`holds` (`Locate`) e `list` (`List`) di `host/mod.rs`, con `ask` per le
operazioni senza `Part`. Tutte passano da `question`: su una connessione
ancora `Connecting` falliscono subito con `RemoteError::Connecting` --- la
connessione l'ha già aperta `host_of` --- e su una `Unresponsive` con
`RemoteError::Unresponsive`, senza mandare niente. Altrimenti `receive`
aspetta la risposta intera fino a una scadenza sola, `Patience::Until`, a
`Connection::timeout` dall'invio (`remote-timeout`, 2 s). Le letture e le
scritture aspettano invece ogni cornice per sé, `Patience::Frame` di 2 s:
i loro byte durano quanto durano; le visite, `Patience::Unbounded`, finché
il loro chiamante le lascia. `~` e un percorso non assoluto si leggono
dalla home del saluto (`from_home`, come `files::at_home`), e
`/ssh:dev:` è la home.

*La memoria breve* (`host/remote/cache.rs`). Ogni `Connection` ha una
`Cache`: le risposte di `Stat` e di `List`, ciascuna con il percorso
chiesto, senza la `/` finale, e l'istante in cui è arrivata, sotto un
`Mutex` suo. `status` e `list` la guardano prima di chiedere, e vi tengono
ciò che arriva; `holds` risponde dall'elenco tenuto della directory, o da
una `Stat` tenuta che ha trovato qualcosa, e altrimenti chiede la `Locate`,
che non si tiene. Una risposta vale `remote-cache-ttl` secondi, 2 per
default, 0 o nil nessuno; le scadute si tolgono a ogni inserimento. Ciò che
l'editor stesso fa a un percorso dimentica il percorso, ciò che ci sta
sotto e la sua directory (`Cache::forget`): `write_checked` (e quindi
`copy_to`), `delete`, `rename` (i due nomi), `copy` (la destinazione),
`make_dir` (con PARENTS anche le directory sopra), dopo la risposta, così
che ciò che una domanda ha tenuto nel frattempo non resti.
`remote-forget-cache` (`primitives/remote.rs`) dimentica un nome, letto
con la home come le domande lo chiedono, o tutto. Il completamento fa così
un giro al primo tasto e nessuno ai seguenti; dired un giro per elenco.

*La sorveglianza* (`host/remote/watch.rs`). Il turno del watcher
(@lavori-editor) guarda un file di un'altra macchina senza la rete. Per un buffer con
`auto-revert-mode` il cui file è remoto, `EditorState::heard`
(`jobs/watcher.rs`) tiene fra i dati del buffer, sotto `remote-watch`, una
`Watch`: la connessione, per riferimento debole, il numero della richiesta, il
percorso, l'intervallo e il ricevitore degli `Event` che le dà
`Connection::listen`. Al primo turno, e a uno che la trova di un'altra
connessione, di un altro percorso, di un altro `watch-file-interval` o di una
connessione finita, `Watch::start` manda la richiesta `Watch` --- il
percorso, il timbro registrato dal buffer, l'intervallo in millisecondi --- e
non ne aspetta la risposta (`Pending::forget`); su una connessione che si
apre, la richiesta parte con il saluto. L'agente guarda il file a ogni
intervallo e manda un `Event` quando ciò che trova non è ciò che ha trovato
l'ultima volta. Un file detto indisponibile si sorveglia dal timbro «nessun
file», perché il primo sguardo dica che cosa c'è. A ogni turno `Watch::news`
prende senza attendere gli `Event` arrivati e risponde ciò che dice l'ultimo,
se ne è arrivato uno dopo la domanda precedente; altrimenti il turno passa al
buffer seguente, senza un thread e senza una richiesta. Ciò che l'`Event` dice
prende il posto della `stat` in `file_check_from`, e la decisione resta quella
di `store_file_check`: un file cambiato si legge con una `Read` nella corsia
`Watch`. Un controllo che la corsia rifiuta, o che trova il file
indisponibile, fa ripetere la notizia al turno dopo (`Watch::again`), come un
file locale si riguarda. Il buffer chiuso, quando se ne va, porta via i suoi
dati, e il `Drop` della `Watch` toglie l'ascolto (`Connection::unlisten`) e
manda `Unwatch` senza aspettarlo: la connessione, non più usata, può di nuovo
chiudersi da sé.

*dired e gli host.* `dired` (`dired.lisp`) espande il nome e chiede la
connessione con `remote-connect`, che richiama subito per un nome locale o
una connessione aperta, e altrimenti quando si apre: il seguito fa
`file-directory-p` e l'elenco. Finché non ha richiamato, dice `Connecting
to`. Dopo `/ssh:` il completamento dà gli host: `split_for_completion`
(`paths.rs`) divide un nome remoto dopo il prefisso, sulla sola `/`, e uno
il cui host si sta scrivendo dopo `/ssh:` (`paths::METHOD`), che
`local::file_completions` riconosce e completa fra gli host che riceve,
chiesti solo allora. `file-name-completions` e il prompt dei comandi
(`primitives/commands.rs`) le passano `file_names::remote_hosts`, che
chiama la funzione Lisp `remote-hosts` di `remote.lisp`: la lettura di
`~/.ssh/config` e di `known_hosts` che era di eshell, e che eshell ora
chiama.

*Cancellare, rinominare, copiare.* `delete-file`, `rename-file`, `copy-file`
e `make-directory` (`primitives/filesystem.rs`) leggono ogni nome con
`connected_host`, che dà la home al `~` e non aspetta. Sulla stessa macchina
--- lo stesso host, o due connessioni con la stessa terna,
`Host::same_machine` --- ciascuna è una richiesta: `Delete`, `Rename`, `Copy`,
`MakeDir`. `copy-file` fra due macchine è `Host::copy_to`: una `Read` su una e
sull'altra una `Write` che non aspetta nessun timbro, e rifiuta quindi un file
già presente; una directory non si copia. `rename-file` fra due macchine si
rifiuta.

`remote_file_tests` usa un falso ssh come quello di `remote_tests`, che a
`-G` stampa la stessa terna per ogni nome, e l'agente vero, già tenuto
dall'altra parte. `find-file-async "/ssh:dev:~/notes.txt"` dice che si
connette, poi apre `notes.txt`, che visita `/ssh:dev:HOME/notes.txt` e si
annuncia come `/ssh:dev:~/notes.txt`; `read-file-to-string` legge lo stesso
file, e `find-file` su un host appena chiesto fallisce dicendo che si
connette. `revert-buffer-async` rilegge; dopo `remote-disconnect`,
`revert-buffer` fallisce dicendo che si connette, e `revert-buffer-async`
rilegge a connessione riaperta. `/ssh:alias:~/notes.txt` torna al buffer
aperto da `/ssh:dev:`. Due letture tenute ferme su `dev` riempiono la sua
corsia, una terza è rifiutata, e un file locale si apre lo stesso.
`save-buffer` e `save-buffer-async` scrivono il file di là; cambiato di là,
`save-buffer` chiede, e scrive dopo il sì. `write-file` legge `~` di là, e
dopo `remote-disconnect` `save-buffer` fallisce dicendo che si connette mentre
`write-file-async` aspetta e scrive. Un falso ssh che passa all'agente solo i
primi 64 KiB dell'editor, con `dd`, taglia una `Write` di 2 MB: il salvataggio
è incerto, il buffer modificato, la copia di recupero c'è. Un file di 300 KB
copiato di là e poi di qua è lo stesso byte per byte, e nessuna delle due
copie scrive su un file che c'è; `make-directory`, `rename-file`, `copy-file`
e `delete-file` agiscono di là, e un rename verso questa macchina è rifiutato.
Un falso ssh che trattiene 600 ms, in un file suo, ciò che l'editor manda
fa di ogni domanda un giro lungo: `dired` su `/ssh:dev:~` dice che si
connette e poi elenca la home; il completamento in `~/src` dura un giro al
primo tasto, e ai due seguenti non manda un byte; un file creato di là non
si vede finché `remote-forget-cache` non lo dimentica, e una directory fatta
da `make-directory` si vede subito. Con `remote-timeout` a 0,2 s,
`file-directory-p` fallisce dopo la scadenza e prima della risposta, e su
`/ssh:other:`, mai aperto, fallisce subito e apre la connessione. Un
`remote-hosts` del test dà gli host dopo `/ssh:`, senza aprire niente.
`watcher_tests` serve l'agente nel processo del test: un file riscritto di là
si ricarica quando la sua `Watch` lo sente; uno che non cambia non costa una
richiesta in una ventina di sguardi dell'agente, con la memoria breve
dimenticata a ogni turno, e il suo buffer chiuso manda l'`Unwatch`.

Nove decisioni:

+ *Aspettare fuori dalle corsie.* Aprire una connessione può costare secondi e
  una password, e una `Read` mandata prima del saluto aspetterebbe in coda la
  scadenza di due secondi per cornice, e fallirebbe. `find-file-async` aspetta
  quindi il saluto in un thread suo, come `remote-connect`, e chiede la
  lettura nel seguito, quando l'host risponde e la sua home è nota. Il costo è
  un thread per apertura in attesa, che nessuna corsia limita, e un seguito
  che rifà i controlli della richiesta: la finestra, il buffer, il già
  visitato. Scartato: aspettare dentro il lavoro della lettura, che terrebbe
  una corsia per tutta la password, e il controllo «già visitato» fino alla
  fine della lettura; una lambda Lisp passata a `remote-connect`, che
  dovrebbe portare con sé AFTER e la richiesta.
+ *Le sincrone falliscono.* La password si chiede sul thread dei comandi, e
  una primitiva sincrona che aspettasse lì la connessione aspetterebbe sé
  stessa. `connected_host` risponde quindi subito che l'host si sta
  connettendo, e la connessione si apre intanto. Il costo è che un `find-file`
  da Lisp su un host mai aperto fallisce la prima volta: chi lo scrive usa
  `find-file-async` o `remote-connect`. Scartato: aspettare con una scadenza,
  che con una password è uno stallo fino alla scadenza.
+ *La terna, non il prefisso.* Due buffer dello stesso file, aperti da due
  alias, si salverebbero l'uno sopra l'altro. Il controllo «già visitato»
  confronta quindi la terna di `ssh -G` e il percorso, e il buffer resta
  quello aperto per primo. Il costo è una ricerca fra le connessioni per ogni
  buffer confrontato, e una macchina che si riconosce solo dopo che la sua
  connessione ha chiesto `ssh -G`. Scartato: riscrivere il nome con un
  prefisso canonico, che cambierebbe il nome che l'utente ha scritto; unire le
  connessioni di due alias, che costano un processo ssh e non valgono la
  complicazione.
+ *Contare per host.* Le corsie sono nate per un disco di rete che non
  risponde: due letture ferme rifiutano ogni altra apertura. Con gli host
  remoti un host lento fermerebbe anche i file di questa macchina. Il limite
  si conta quindi per macchina, dal prefisso della chiave, che nomina già il
  file. Il costo è un thread per lavoro in volo su ogni host lento, fino al
  limite di ciascuno. Scartato: una corsia unica per tutti gli host remoti,
  che farebbe aspettare un host per un altro; un argomento in più a
  `start_file_io`, che ogni chiamante dovrebbe passare.
+ *Incerto dopo l'invio.* Una `Write` partita può essere stata eseguita:
  l'agente può aver fatto il rename, e la risposta essersi persa con la
  connessione. Solo il `Fail` dell'agente, o un rifiuto prima dell'invio,
  dice quindi che non è stato scritto niente; il resto è `Uncertain`, come
  una scrittura locale che non si verifica. Il costo è che si dice incerta
  anche una `Write` mai arrivata all'agente, e l'utente salva di nuovo.
  Scartato: una `Stat` alla riconnessione per confrontare il timbro, che
  aspetta una connessione che può non tornare e non distingue la scrittura
  di un altro.
+ *La copia passa dall'editor, intera.* Due agenti non si parlano, e due
  macchine possono non raggiungersi. `copy-file` fra due macchine legge
  quindi il file intero e lo scrive dall'altra parte con la `Write` di un
  salvataggio, che non scrive su un file già presente. Il costo è il file
  in memoria e i byte due volte sulla rete; una directory non si copia.
  Scartato: passare i `Part` della `Read` alla `Write` mentre arrivano, che
  vuole la lunghezza prima e un modo di annullare la `Write` se la `Read` si
  ferma a metà; `scp` fra le due macchine, che possono non vedersi.
+ *La memoria breve.* Il completamento elenca una directory a ogni tasto, e
  dired chiede di ogni nome che cosa è: senza memoria ogni tasto è un giro.
  La connessione tiene quindi le risposte di `Stat` e di `List` per due
  secondi, e l'editor dimentica da sé ciò che cambia lui stesso. Il costo è
  che per due secondi non si vede un file creato da una shell o da un altro,
  e che chi lancia comandi di là deve chiamare
  `remote-forget-cache`. Scartato: una memoria lunga, che nasconderebbe i
  file degli altri; una sorveglianza `Watch` per ogni directory elencata,
  che costa all'agente e non serve a un elenco chiesto una volta; rendere
  asincrone tutte le primitive, che cambierebbe ogni modulo.
+ *Il thread dei comandi non apre connessioni.* Un'apertura può chiedere una
  password, e la password si chiede su quel thread. Le domande sincrone di
  `Host` falliscono quindi subito su una connessione senza saluto, come
  `connected_host`, e su una che non risponde; le altre aspettano al più
  `remote-timeout`, intero e non per cornice. I comandi da cui comincia il
  lavoro su un host --- `find-file-async`, `dired` --- chiedono la
  connessione con `remote-connect` e continuano nel seguito. Il costo è che
  la prima domanda a un host mai aperto risponde come se non ci fosse
  niente: un `file-exists-p` dà nil. Scartato: aspettare con una scadenza,
  che ferma l'editor per tutta la scadenza ogni volta che serve una
  password; una scadenza per cornice anche per le domande, che con un
  elenco lungo a pezzi aspetterebbe più di `remote-timeout`.
+ *Sorvegliare di là.* Un watcher che a ogni turno chiedesse una `Stat` per
  ogni file remoto aperto farebbe un giro ogni tre secondi per file anche
  quando niente cambia, e la memoria breve lo eviterebbe solo in parte. Ogni
  file remoto ha quindi una `Watch`, mandata una volta, e il turno legge
  l'ultimo `Event` arrivato, agendo solo su uno nuovo. Il costo è un thread di
  sguardi nell'agente, una notizia che arriva fino a due intervalli dopo il
  cambiamento, e una `Watch` rifatta quando cambiano l'intervallo o la
  connessione. Scartato: la `Stat` a ogni turno, con o senza memoria;
  confrontare a ogni turno l'ultimo `Event` con il timbro del buffer, che dopo
  un salvataggio dell'editor, finché l'agente non ha guardato, vedrebbe un
  cambiamento che non c'è; mandare `Unwatch` da `close_buffer`, che non
  coprirebbe un buffer che cambia file o connessione.

== I processi <remoto-processi>

Un processo parte sulla macchina della directory corrente, come un nome
relativo si legge lì: `process-start`, `shell-command-start` e
`shell-command-to-string` chiedono a `connected_host` la macchina di
`default_directory`, che è quella di `with-directory` prima di quella del
buffer. Su questa il processo parte con `host::local::spawn`
(@processi-figli); su un'altra `spawn_remote` (`host/process.rs`) manda
all'agente una `Spawn` con lo stesso `Spec` (@remoto-protocollo) e ne aspetta
la risposta, al più `remote-timeout`: il numero del processo, che è anche
quello del canale del suo input; l'output è il seguente, gli errori quello
dopo (@remoto-agente). Una connessione che non ha ancora salutato non si
aspetta: `connected_host` lo dice, e il processo non parte.

- *Che cosa parte.* `process-start` manda programma e argomenti come sono, in
  una sessione sua; un comando di shell è `/bin/sh -c COMANDO`, o
  `cmd /C COMANDO` se il saluto dice `windows`, in un gruppo suo e con stdout
  e stderr in un canale solo, qualunque sia il sistema di qui. `shell-command-to-string` lascia andare il canale degli errori: un
  `ChannelReader` lasciato restituisce la finestra di ciò che arriva, e il
  programma non si ferma per loro.
- *I canali al posto delle pipe.* `Pipes` tiene un `Write` e dei `Read`: le
  pipe di un processo di qui o, di uno di là, il `ChannelWriter` dell'input e
  i `ChannelReader` dell'output e degli errori (@remoto-connessione).
  `converse` e i thread che legge e scrive sono quelli di un processo locale,
  e così la coda limitata e le consegne di `tick`: un lettore che trova la
  coda piena smette di leggere, la finestra non torna all'agente, e l'agente
  smette di leggere il programma, che aspetta come davanti a una pipe piena.
  I thread sono gli stessi, non uno di più.
- *Il processo* è il caso `Remote` di `Process`: il numero di là, la
  connessione per riferimento debole, come una `Watch`, e il ricevitore del
  suo `Exit` (`listen`), finché non è stato aspettato. `stop_process` manda
  `Stop`; `signal` e `kill` mandano `Signal` con il codice del segnale; nessuno
  aspetta la risposta, e niente parte dopo `reap`. `reap` guarda a intervalli
  se l'`Exit` è arrivato e ne legge il codice o il segnale; `abandon` manda
  `KILL` e smette di ascoltare. Un processo remoto non si registra con
  `remember_child_process`: alla chiusura della connessione l'agente ferma i
  suoi.
- *La fine.* `reap` risponde con un `Ended`: `Exited`, `Killed`, o `Lost`
  quando il ricevitore dell'`Exit` si scollega perché la connessione è
  finita. `converse` ne fa `Status::Lost`, che `process-status` dice `lost`;
  il buffer di un comando di shell finisce con `--- connection lost ---`. Un
  errore di lettura su una connessione finita (`Process::lost`) non è del
  programma: la lettura finisce lì, e l'uscita dice il resto.
- *L'ambiente* è quello di login della macchina remota, che l'agente chiede
  alla sua shell (@remoto-agente), con sopra le variabili di `:environment`;
  ciò che `apply_environment` elenca resta qui.
- *Il terminale.* `term-start` in una directory remota chiede all'agente,
  con `spawn_remote_pty`, una `Pty` con la misura del terminale invece di
  una `Spawn`, e `resize_remote` gli manda le misure dopo; i canali, il
  processo e la sua fine sono questi (@term-remoto).
- *La password.* `process-send-password` mette in coda per l'input i byte del
  segreto, come per un processo di qui, e il `ChannelWriter` li manda in una
  cornice `Data` senza farne una stringa; ssh li cifra.
- *`man` resta qui.* `manpage--system-page` si avvolge in `with-directory`
  sulla directory dei dati, o sulla home se non c'è: il `MANPATH` che dà con
  `setenv` e le pagine che cerca sono di questa macchina, anche da un buffer
  remoto.

Due decisioni:

+ *La directory decide.* Un processo deve partire dove l'utente lavora: un
  `make` da un buffer remoto vuole i file di là, e un nome relativo nel suo
  output si legge di là. La macchina è quindi quella della directory
  corrente, come per un nome relativo, e `with-directory` vince sul buffer.
  Il costo è che un processo che deve restare qui va avvolto in
  `with-directory`: `man`, tra i moduli distribuiti, e quello di un modulo
  dell'utente che non lo sa. Scartato: un argomento `:host` per ogni
  primitiva, che ogni chiamante dovrebbe passare e che ripeterebbe ciò che la
  directory dice già; tenere i processi sempre qui, che farebbe correre un
  `M-!` di un buffer remoto sui file sbagliati.
+ *`setenv` non attraversa.* L'ambiente dell'editor è di questa macchina: il
  suo `PATH` nomina programmi installati qui, la sua `HOME` una directory di
  qui. Un processo remoto parte quindi con l'ambiente di login di là, come in
  una sessione ssh, e sopra solo le variabili di `:environment`, che il
  chiamante dà per quel processo. Il costo è che una variabile messa con
  `setenv` per tutti i processi non arriva di là, e va ripetuta in
  `:environment`. Scartato: mandare le variabili cambiate da `setenv`, che
  porterebbe di là un `PATH` di qui; mandare l'ambiente intero, che farebbe
  lo stesso con tutte le altre.

== Gli agenti nell'eseguibile <remoto-distribuzione>

L'eseguibile dell'editor può portare con sé gli agenti degli altri sistemi,
come porta i moduli, i temi e le pagine (@dati-distribuiti): l'agente
viene dalla stessa compilazione dell'editor, e una macchina remota senza
internet lo riceve lo stesso. La costruzione ha due passi, perché Cargo
stabile non sa compilare un binario del workspace per altri sistemi e
metterlo dentro un altro: prima gli agenti, poi l'editor.

- *Gli agenti.* `scripts/build-agents.sh [AGENTE...]` compila `rsedit-agent`
  in release per `linux-x86_64`, `linux-aarch64`, `macos-universal` e
  `windows-x86_64`, tutti per default, e copia ognuno in
  `target/agents/SISTEMA-ARCH/rsedit-agent`, o sotto `RSEDIT_AGENTS_DIR`,
  quello di Windows senza `.exe`; poi scrive `SHA256SUMS` di tutti gli
  agenti che ci sono, anche di quelli compilati prima. Linux, statico con
  musl: lo script dà `linker = "rust-lld"` ai due target musl con
  `--config`, per l'agente soltanto. macOS (`universal2-apple-darwin`, le due architetture in un file) e
  Windows (`x86_64-pc-windows-gnu`): `cargo zigbuild`, alle versioni di
  `scripts/agents-requirements.txt`. Nomi e strumenti si controllano prima
  di compilare: senza cargo-zigbuild, un agente per macOS o Windows è un
  errore che dice come installarlo.
- *La feature.* `embedded-agents`, del crate `rsedit` e non di
  `rsedit_core`, spenta per default. Il `build.rs` della radice, con la
  feature, legge `target/agents` o `RSEDIT_AGENTS_DIR` e scrive in
  `OUT_DIR/agents.rs` la tabella `AGENTS`: ogni `SISTEMA-ARCH` che ha un
  `rsedit-agent`, in ordine di nome, con i byte presi con `include_bytes!`.
  Senza nessun agente, `cargo::error` ferma la compilazione e dice dove ha
  guardato e come costruirli. Senza la feature non fa niente.
- *Il nucleo.* `main`, subito dopo `askpass_helper`, passa la tabella a
  `embed_agents`, che la tiene in un `OnceLock` di
  `host/remote/bootstrap.rs`: la prima volta vale, le altre no. L'apertura
  cerca l'agente di `SISTEMA-ARCH` prima nella tabella, poi in
  `remote-agent-directory`, poi, per il sistema dell'editor, accanto
  all'eseguibile (@remoto-connessione); dalla tabella i byte si copiano in
  memoria e il loro hash si calcola come per un file, senza passare dal
  disco.
- *`rsedit --agents`* elenca, una riga per agente, il nome e l'FNV-1a che il
  suo saluto dirà, da `embedded_agents`, ed esce prima di ogni editor;
  senza la feature dice che l'eseguibile non ne porta.
- *La CI.* In `release.yml` il job `agents`, su Ubuntu, installa i target e
  cargo-zigbuild, esegue lo script e carica `target/agents` come artefatto.
  Il job `build` lo aspetta (`needs: agents`), lo scarica in
  `target/agents` e compila con `--features embedded-agents`. Sui runner
  macOS e Windows esegue una volta con `--print-env` l'agente del proprio
  sistema, copiato con il bit di esecuzione e con `.exe`; nel passo
  dell'archivio controlla `SHA256SUMS` e confronta `rsedit --agents` con
  l'FNV-1a dei file, nell'eseguibile e in quello estratto dall'archivio.

`options_tests` controlla che `--agents` sia un'opzione e, dopo `--`, un
file. La tabella si prova costruendola: `cargo build` senza la feature,
con la feature e senza agenti, che fallisce dicendolo, e con gli agenti,
dove `rsedit --agents` li elenca; la CI fa lo stesso confronto a ogni
release.

Tre decisioni:

+ *Gli agenti dentro l'eseguibile.* Un editor senza agenti chiede a chi lo
  usa di procurarsi quello giusto per ogni macchina, della stessa
  compilazione. Dentro, l'eseguibile resta tutto ciò che c'è da copiare, e
  una macchina remota senza internet funziona. Costa circa 9,7 MB con i
  quattro agenti: 2,2 MB quello per Linux x86_64, 1,8 quelli per Linux
  aarch64 e per Windows, 3,9 l'universale per macOS. Scartato, per ora:
  scaricarli dalla release sulla macchina remota, come fa VS Code dal suo
  CDN, che chiede internet di là; resta la strada se l'eseguibile
  diventasse troppo grande, con lo SHA-256 che lo script controlla preso da
  `SHA256SUMS` nell'editor e non dal posto da cui scarica. L'altra, senza
  rete: comprimerli in CI con `gzip` e decomprimerli di là con `gzip -dc`
  dopo `dd`, circa la metà, tranne su Windows, che `gzip` non ha.
+ *Una feature, e una compilazione che fallisce senza agenti.* Con la sola
  variabile `RSEDIT_AGENTS_DIR` un percorso sbagliato darebbe in silenzio un
  editor senza agenti. La feature dice l'intenzione, e chi la chiede senza
  agenti ha un errore; spenta, `cargo build` resta quello di sempre, e chi
  sviluppa non ha bisogno di compilatori incrociati. Il costo è un comando
  in più prima della compilazione. Scartato: un `build.rs` che lancia cargo
  per gli agenti, che vorrebbe un'altra directory `target`, ricompilerebbe
  il nucleo e porterebbe la compilazione incrociata dentro ogni build; le
  dipendenze da artefatti (`-Z bindeps`), la risposta giusta ma instabile.
+ *`rust-lld` per Linux, cargo-zigbuild per macOS e Windows.* Il problema è
  collegare eseguibili per altri sistemi da una macchina Linux. Rust porta
  `rust-lld` e la libreria C di musl: per Linux basta, senza compilatore C
  né Docker. Zig porta la libreria di sistema di macOS e quelle MinGW di
  Windows. Un job solo, su Ubuntu, e lo stesso comando in locale. Il costo
  è uno strumento fuori da Cargo, a versioni fissate perché un
  aggiornamento non cambi gli eseguibili, e la prova che solo il sistema
  vero dà, fatta dai suoi runner. `rust-lld` lo dà lo script, non
  `.cargo/config.toml`: lì varrebbe anche per l'editor musl della release,
  che le dipendenze della finestra fanno collegare con `-ldl`, trovato con
  `cc` nella libreria vuota della glibc e da `rust-lld` da nessuna parte.
  Scartati: compilare gli agenti sui runner
  macOS e Windows, che allunga la CI e non aiuta chi lavora in locale;
  `cross`, che chiede Docker; osxcross, che chiede l'SDK di Apple.

== Le piattaforme <remoto-piattaforme>

La macchina remota è Linux, macOS o Windows. Lo script vuole `sh`, `uname`,
`dd`, `mkdir` e `mv`, che ci sono sui primi due, e l'agente è un programma
solo, compilato per ognuno; cambiano l'agente che l'editor manda e la shell di
login. Windows ha un avvio suo.

- *Linux.* `x86_64` e `aarch64`, con gli agenti `linux-x86_64` e
  `linux-aarch64`, statici con musl, che girano su ogni distribuzione
  (@remoto-distribuzione). Un'altra architettura ha un agente solo se
  qualcuno lo compila e lo mette in `remote-agent-directory`.
- *macOS.* `uname -s` dice `Darwin` e `uname -m` `arm64` o `x86_64`, che
  `need` legge come Rust: `macos`, e `aarch64` o `x86_64`. `agent_name`, in
  `host/remote/bootstrap.rs`, dà `macos-universal` a ogni Mac, l'agente con
  le due architetture in un file, e `SISTEMA-ARCH` a ogni altra macchina: è
  il nome che l'apertura cerca nella tabella dell'eseguibile e in
  `remote-agent-directory`, dopo `RSEDIT-NEED` e per il saluto, il cui hash
  si confronta così con quello dell'universale. Accanto all'eseguibile
  resta l'agente del sistema e dell'architettura dell'editor. Sul Mac va
  acceso «Login remoto».
- *Windows.* OpenSSH Server dà il comando a cmd, che allo script risponde
  sugli errori `'sh' is not recognized`. `bring_up`, in
  `host/remote/bootstrap.rs`, consegna gli errori di ogni ssh che avvia alla
  connessione in un `Errors`, che ne manda una copia all'apertura finché
  ascolta; se ssh finisce senza risposta e `cmd_answered` la trova lì,
  l'apertura chiama `Settings::remember`, che `remote_settings`
  (`editor/settings.rs`) fa scrivere nei valori della sessione, sotto
  `remote-host-systems` come `set-session-value`, e riavvia ssh con
  `windows_agent_command` (`wire/ssh.rs`). Quel comando esegue
  `%LOCALAPPDATA%\rsedit\agent\VERSIONE\rsedit-agent.exe`, se c'è, con lo
  stdin e lo stdout del canale; se no scrive `RSEDIT-NEED windows ARCH`, con
  `%PROCESSOR_ARCHITECTURE%`, che `need` legge come `x86_64` o `aarch64`.
  Allora l'apertura scrive l'agente in un file temporaneo e lo copia con
  l'sftp accanto a `remote-ssh-program` (`sftp_program`), in un processo a
  parte con le stesse domande di ssh, con i comandi di `sftp_commands`, e
  riavvia il comando. `Settings::windows`, la variabile
  `remote-host-systems` e poi il valore della sessione, fa partire da lì.
  `Later` legge gli errori di un ssh dopo l'altro: finiti quelli di uno,
  aspetta il successivo, finché l'apertura non ne ha più.
- *L'agente Windows.* È il codice dell'editor su Windows: i processi senza
  gruppi né `TERM`, che `Stop` uccide subito, da soli, e a cui di `Signal`
  arrivano solo `TERM` e `KILL`, che li uccidono, mentre gli altri rispondono
  falso; l'ambiente della sessione, senza una shell di login. Un comando di
  shell è `cmd /C`, perché `shell_invocation` guarda il sistema del saluto e
  non quello di qui. Con `Install`, `write_agent` rinomina l'eseguibile che
  gira in `rsedit-agent.old`, togliendo quello di un `Install` precedente, e
  scrive il nuovo al suo posto; `run_again` ferma il thread che legge
  l'input, annullandone la lettura con `CancelSynchronousIo` finché non è
  finito, poi avvia il nuovo con gli stessi argomenti e gli stessi handle e
  ne aspetta la fine.
- *La shell di login.* Su macOS è zsh, che `eshell-shells` non ha:
  `eshell--default-shell` dà `sh`, come per ogni shell di login senza un
  profilo (@mod-eshell).
- *La directory di runtime.* macOS non ha `XDG_RUNTIME_DIR`: senza
  `RSEDIT_RUNTIME_DIR`, i socket delle sessioni e quello delle domande di
  ssh stanno in `/tmp/rsedit-UID`, come su ogni Unix che non lo ha
  (@remoto-schermo).

`remote_tests` prova la scelta con un falso `uname` nel `PATH` della
macchina, che dice `Darwin arm64` e poi `Darwin x86_64`: in entrambi i casi
la macchina tiene l'agente di `macos-universal`, un falso di due righe, che
chiude la connessione senza far passare decine di MB per `dd`. Con
`SHELL=/bin/zsh` nel falso `ssh`, `host-getenv` dà `/bin/zsh` ed
`eshell--default-shell` dà `sh`, che zsh ci sia o no. `remote_tests` e
`remote_file_tests` mettono l'agente compilato sotto il suo `agent_name`,
così su un Mac lo trovano. In `release.yml` il passo «Run workspace tests»
gira anche sui due runner macOS, `macos-15` e `macos-15-intel`, con
`ssh_tests`, `remote_tests` e `remote_file_tests`, lo script e il falso
`ssh` con l'agente compilato lì, che gira davvero, con la zsh di login del
sistema; e con `server_tests`, `client_tests` e `attach_tests`, le sessioni
sui socket del Mac. Per Windows `remote_tests` ha un falso `ssh` che allo
script risponde come cmd, sugli errori, e al comando per Windows esegue
l'agente dove `%LOCALAPPDATA%` lo mette o dice `RSEDIT-NEED windows AMD64`, e
un falso `sftp` accanto, che fa ciò che i comandi chiedono nella home: la
prima connessione avvia lo script, il comando, sftp e il comando; la seconda,
con i valori della sessione che la prima ha scritto, solo il comando.
`agent_tests` ha, solo per Windows, un `cmd /C` che stampa ed esce con il suo
codice, e un processo fermo su `set /p` a cui `INT` non arriva e che `Stop`
uccide; li compila `cargo check --tests --target x86_64-pc-windows-gnu`, e li
eseguirebbe un runner Windows.

Cinque decisioni:

+ *Un nome per tutti i Mac.* Il problema è che un Mac dice la sua
  architettura, e l'editor ha un agente solo per le due. `agent_name` lo
  dice in un punto, per la tabella, la directory e il messaggio d'errore.
  Il costo è che un agente compilato a mano per un'architettura sola va
  anche lui sotto `macos-universal`, e serve solo i Mac di quella.
  Scartati: cercare prima `macos-ARCH` e poi `macos-universal`, due nomi
  per una cosa e due posti da guardare; portare l'universale due volte,
  sotto `macos-aarch64` e `macos-x86_64`, 3,9 MB in più.
+ *sh sul Mac.* Il problema è che la shell di login di un Mac è zsh, e
  `eshell-shells` ha profili per bash, sh, cmd e PowerShell. Il ripiego
  c'era già: una shell di login senza profilo dà sh, che ogni Mac ha e il
  cui profilo è provato. Il costo è che alias e funzioni di `~/.zshrc` non
  ci sono. Scartati: zsh con il profilo di sh, il cui prompt dice la
  directory con `${PWD}`, che zsh non espande senza `PROMPT_SUBST`, e il
  buffer non seguirebbe più la shell; un profilo per zsh, che resta da
  scrivere.
+ *Windows con una connessione in più, la prima volta.* Il problema è che la
  shell di Windows non è `sh`, e lo script non gira. L'editor prova lo
  script, riconosce la risposta di cmd e ricorda la macchina; l'agente si
  copia con sftp, che OpenSSH su Windows ha, e poi è lui il comando di ssh,
  senza una shell in mezzo. Il costo è la prima volta: quattro avvii, e
  sftp, una connessione a parte, che senza un master chiede di nuovo la
  password; e il testo di cmd è quello di un Windows inglese, su un altro
  la macchina va in `remote-host-systems`. Scartati: uno script PowerShell
  che legge i byte dallo stdin e poi lo passa all'agente, perché PowerShell
  e .NET hanno i loro buffer, e quanto leggono oltre ciò che si chiede non è
  garantito; un comando che vada bene sia per sh sia per cmd, che
  funzionerebbe per sbaglio; `sftp -b`, che mette `BatchMode=yes` e non
  chiede la password.
+ *Sul Mac i test della connessione, non tutti.* Il problema è provare
  l'agente di macOS dove gira davvero, che la compilazione incrociata non
  prova. I test dello script, del falso `ssh` e delle sessioni passano per
  `sh`, `dd`, l'agente, i suoi processi e i socket del sistema; il costo è
  il tempo dei due runner macOS a ogni release. Scartato: tutti i test del
  workspace anche lì, che proverebbero il terminale e la finestra, non la
  macchina remota, e allungherebbero la CI.
+ *Su Windows il vecchio agente aspetta il nuovo.* Il problema è che Windows
  non ha `exec` e non lascia scrivere sopra un eseguibile che gira. Il
  vecchio si rinomina, che Windows permette, mette il nuovo al suo posto, lo
  avvia sugli stessi handle e aspetta: il thread che leggeva l'input, fermo
  su una lettura, la vede annullata, e nessun byte del nuovo finisce a lui.
  Il costo è un processo in più finché la connessione dura, un
  `rsedit-agent.old` lasciato accanto, e una chiamata di Windows nel codice.
  Scartati: far passare l'input dal vecchio al nuovo, una copia in più di
  ogni cornice; uscire e farsi riavviare dall'editor, che chiede un'altra
  connessione e un'altra password.

== Il taglio allo schermo <remoto-schermo>

`rsedit --server NOME` è un terzo front-end, `src/server/`, accanto a `tui/` e
`gui/`, e c'è solo su Unix (`#[cfg(unix)]`). `main` lega il socket della
sessione con `server::listen` prima di costruire l'editor, così un nome già in
uso non costa un editor; poi lo costruisce come per il terminale ---
`create_global_env`, il log, la sessione, i file della riga di comando --- e,
prima di guardare se lo standard input è un terminale, chiama
`Listening::run`, che non apre né un terminale né una finestra (@ciclo-vita).
Il socket ha il nome della sessione nella directory di esecuzione,
`AppDir::Runtime` (@directory). Se c'è già e qualcuno vi risponde, è una
sessione viva e il nome si rifiuta; se nessuno vi ascolta, l'ha lasciato una
sessione uccisa, e si toglie. Il socket se ne va quando `Listening` si
distrugge, anche mentre un panic si srotola.

Il ciclo è quello di `tui_main` (@ciclo-tui), con gli eventi che vengono dai
client invece che dal terminale: compone una fotografia quando qualcosa è
cambiato, aspetta al più `next_redraw_in` e `drag_scroll_in`, chiama `tick`
quando l'attesa scade, e si fa svegliare da `on_background_change`. Tocca
l'editor solo lui, sul thread di `main`; gli altri thread parlano con i
client:

#ref-table(
  columns: (4.6cm, 1fr),
  header: ([Thread], [Che cosa fa]),
  [`session clients`], [Accetta le connessioni. Per ognuna avvia uno scrittore e un lettore, e la consegna al ciclo prima che il lettore cominci, così il ciclo la conosce prima di ciò che manda.],
  [`session client N reader`], [Legge il saluto del client, chiude chi parla un altro protocollo, e passa al ciclo le cornici nell'ordine in cui arrivano. Risponde da sé a `Request::Status`, con i contatori atomici che il ciclo aggiorna: `--sessions` ha una risposta anche mentre l'editor esegue un comando. Quando il flusso finisce dice `Gone`.],
  [`session client N writer`], [Scrive il saluto del server, poi ciò che il ciclo gli manda già codificato. Una scrittura che si blocca ferma lui, non l'editor; una che fallisce chiude la connessione.],
)

Una connessione si attacca con il suo primo `Input::Resize`, la dimensione
della sua fotografia: prima non riceve fotografie, ed è ciò che fa
`--sessions`. Prima del `Resize` il client dichiara, con la cornice
`Capabilities`, ciò che sa disegnare, e la sessione compone per ciò che i
client attaccati hanno in comune (@capacita). Ogni evento e ogni richiesta di un client attaccato danno alla
sessione la sua dimensione, con `resize`, se è diversa da quella che ha: la
sessione ha la dimensione dell'ultimo che ha scritto, e le barre dei menu e
delle tab sono del client, che ne toglie le righe dalla dimensione che manda. Gli eventi vanno a
`handle_key_event`, `handle_paste` e `handle_mouse_event`; le richieste
`MenuBar` e `ContextMenu` a `menu_bar` e `context_menu`, con una cornice
`Menu` di risposta che porta il numero della richiesta, e `RunMenuItem`,
`RunNamedCommand`, `TabBar` e `Quit` a `run_menu_item`, `run_named_command`,
`tab_bar_action` e `request_quit`, senza risposta, `Input::Focus` a
`focus_changed`, e `Open`, un file lasciato sulla finestra del
client, a `Local::open`, che lo rifiuta mentre un prompt è aperto. I tipi sono in `screen/messages.rs`:
`FromClient` e `FromServer` sono le cornici di un verso e dell'altro, e
`write_snapshot_to` scrive una fotografia come differenza.

Ogni fotografia composta che cambia qualcosa prende un numero. Ciò che una
fotografia dice una volta sola --- il testo per gli appunti, un menu da aprire
--- se ne toglie, e diventa un debito verso ogni client attaccato, saldato con
la prima fotografia che gli si manda. Per ogni client il ciclo tiene la
fotografia in volo, una al più, e quella confermata, base della differenza
successiva: quando non ne ha in volo e non ha l'ultima, gli manda l'ultima,
preceduta da `State` se `FrontEndState` è cambiato da quello che gli ha
detto. `FrontEndState` porta ciò che un front-end legge oggi dall'ambiente o
valutando Lisp --- `menu-bar-mode`, se la barra delle tab si vede,
`mouse-mode`, se un prompt è aperto, lo stato di vim --- calcolato a ogni composizione come lo calcola la finestra
(`Core::prompt_open`, `Core::vim_state`). Più client vedono la stessa
fotografia, con lo stesso numero.

Quando `is_running` diventa falso --- `quit`, con le domande sui buffer da
salvare nella fotografia come nel terminale --- il ciclo chiude la connessione
di ogni client, sveglia il thread che accetta con una connessione al proprio
socket, così che non trovi più a chi consegnarla e finisca, e il socket se ne
va con `Listening`. `rsedit --sessions` non costruisce un editor:
`list_sessions` prende i socket della directory di esecuzione in ordine di
nome, si connette a ognuno, saluta, chiede `Status` senza attaccarsi e aspetta
al più due secondi. Un socket su cui nessuno ascolta si toglie; uno che tace è
elencato come tale e resta; uno di un altro protocollo dice la sua versione.

`rsedit --attach [HOST:]NOME` è il client, `src/client/`: con il socket solo
su Unix, con ssh ovunque. Non costruisce un editor: `main` lo sceglie prima di `create_global_env`, e
`attach_main` si connette al socket della sessione con `Remote::connect`, che
saluta e legge il saluto del server; se la sessione parla un altro protocollo
dello schermo, dice quale versione di rsedit è e non si attacca. `Remote` va
poi a `tui_main`, o a `gui_main` con `--gui`, gli stessi cicli che disegnano
l'editor del processo: entrambi sono generici sul trait `Backend`
(`src/backend.rs`), che raccoglie ciò che chiedevano a `EditorState` e
all'ambiente --- ciò che il front-end sa disegnare, la fotografia, la dimensione, l'attesa e `tick`, la callback
di `on_background_change`, gli eventi, i menu, `tab_bar_action`,
`request_quit`, `open`, `menu_bar_mode`, `tab_bar_shown`, `mouse_mode`,
`prompt_open`, `vim_state` e `close`.
`Local` lo realizza con `EditorState` ed `Env`, come prima; `Remote` con il
socket, o con ssh:

#ref-table(
  columns: (4.6cm, 1fr),
  header: ([`Remote`], [Che cosa fa]),
  [`session reader`], [Il thread che legge le cornici della sessione. Applica ogni differenza alla fotografia precedente e tiene l'ultima finché il ciclo non la prende; tiene il `FrontEndState` dell'ultima `State`; manda un `Menu` per un canale a chi l'ha chiesto. Sveglia il ciclo con la callback di `on_background_change` a ogni fotografia e quando la connessione finisce.],
  [`snapshot`], [Conferma con `Ack` la fotografia la prima volta che la restituisce: una conferma per fotografia, e il server ne manda un'altra solo dopo. Ne tiene una copia senza il testo per gli appunti e senza il menu da aprire, che ridisegnata non li ridice: gli appunti vanno negli appunti locali per la strada di sempre, la sequenza OSC 52 della TUI o `copy_text` della finestra.],
  [l'attesa], [`next_redraw_in` risponde zero mentre una fotografia aspetta o la connessione è finita, e `None` altrimenti; `tick` e `drag_scroll_in` sono della sessione.],
  [gli eventi], [Diventano `Input`; la dimensione `Resize`, e la prima, da `first_size`, attacca il client; `declare`, prima, manda la cornice `Capabilities`. Un evento del mouse non chiede un frame subito: la fotografia che ne segue arriva da sé.],
  [le richieste], [`menu_bar` manda `MenuBar` e aspetta il `Menu` con il suo numero, al più cinque secondi; i comandi, le voci dei menu, le azioni della barra delle tab e l'uscita diventano richieste senza risposta, un file lasciato sulla finestra `Open`.],
  [lo stato], [`menu_bar_mode`, `tab_bar_shown`, `mouse_mode`, `prompt_open` e `vim_state` rispondono dall'ultimo `FrontEndState`; un messaggio per l'area dell'eco resta sull'ultima riga fino alla fotografia dopo.],
)

Chiudere la finestra chiama `close`, che per `Remote` chiude la connessione;
chiudere il terminale termina il processo, e la connessione con lui. In
entrambi i casi la sessione continua, e un nuovo `--attach` la ritrova.
Quando invece la sessione finisce, il lettore trova la connessione chiusa,
`is_running` diventa falso, il ciclo esce, e `attach_main` dice che la
sessione è finita; una cornice che non si legge chiude il client con un
errore.

Con un HOST il client passa per ssh, ed è la sola parte delle sessioni che c'è
anche su Windows. `Options::parse` divide `HOST:NOME` all'ultimo `:` e legge
HOST con `SshHost::parse`; `Ssh::attach` avvia `ssh` con `ssh_arguments`
(@remoto-connessione) --- `BatchMode=yes` con `--gui`, dove nessuno può
scrivere una password --- e come comando `attach_script`, lo script che cerca
`rsedit` nel `PATH`, in `~/.local/bin` e in `~/.cargo/bin`, poi la copia in
`${XDG_CACHE_HOME:-$HOME/.cache}/rsedit/server/VERSIONE`, ed esegue
`rsedit --attach-stdio NOME`. Lo stdin, lo stdout e lo stderr di ssh sono
pipe, e un thread tiene gli ultimi 64 KiB dello stderr per il messaggio che
dice perché la connessione è finita. `Remote::through` legge con
`read_greeting` fino al saluto e scarta il testo prima; a `RSEDIT-NEED` manda
l'eseguibile stesso, `current_exe`, se il sistema e l'architettura sono quelli
del client, e altrimenti dice che cosa installare; poi i saluti, come
`connect`, ma senza scadenza, perché ssh può stare chiedendo una password. Lo
schermo si prende solo dopo, così ssh la chiede sul terminale. `Remote`
scrive su un `Write` qualunque, il socket o lo stdin di ssh, e il suo lettore
legge un `Read` qualunque: lasciare la sessione chiude lo stdin, il ponte vede
la fine e chiude il socket, e ssh esce. `attach_main` gli dà due secondi, poi
lo uccide; un ssh che esce con 255, il suo codice d'errore, è una connessione
caduta e non una sessione finita.

Il ponte, `rsedit --attach-stdio NOME`, è `server/bridge.rs`, solo su Unix.
`attach_stdio` si connette al socket della sessione, passa lo stdin al socket
con un thread e il socket allo stdout con un `flush` a ogni lettura; quando lo
stdin finisce chiude la metà del socket che scrive, che per la sessione è il
client che se ne va. Se nessuno ascolta chiama la funzione che avvia la
sessione --- un parametro, così i test avviano la loro nel processo --- e
prova il socket ogni 20 ms per dieci secondi. Quella vera, `start_server`,
esegue `$SHELL -l -i -c 'exec RSEDIT --server NOME'` in una sessione di
sistema propria (`in_own_session`, pubblica in `lib.rs`), con l'ambiente di
login come lo chiede l'agente (@remoto-agente), e senza i flussi del ponte:
ssh non si chiude finché qualcuno tiene aperto il suo stdout o il suo stderr.

`server_tests` prova il server con un client scritto con `screen/` soltanto:
un tasto dà una fotografia; due client vedono la stessa, e la dimensione segue
chi scrive; un client che non conferma salta gli stati e riceve l'ultimo, e i
suoi tasti non si perdono; un client che si stacca e un altro che si attacca
ritrovano il buffer modificato; `C-x C-c` toglie il socket; `--sessions`
elenca la sessione viva e toglie il socket morto; `AppDir::Runtime` rifiuta
una directory aperta ad altri o un collegamento. `client_tests` prova `Remote`
contro una sessione nel processo: un tasto torna nella fotografia; un menu
della barra è della sessione e vi si esegue; il testo per gli appunti arriva
una volta; un file lasciato si apre nella sessione; chiudere lascia la
sessione al client dopo; la fine della sessione ferma il client; una sessione
di un altro protocollo è nominata, e non ci si attacca.
`attach_tests` prova il client e il ponte nel processo, su due pipe: un
client si attacca attraverso il ponte; il ponte avvia la sessione che non c'è;
una sessione di un altro protocollo è nominata; il testo prima del saluto si
scarta; ciò che l'altra parte dice al posto del saluto si dice. `tui_tests`,
`tui_menu_tests` e i test della finestra passano con `Local`.

*Le misure.* Prese con rsedit release nel terminale, in uno
pseudoterminale, su un file di 1 154 righe: i byte che la TUI scrive per
ogni azione, e il tempo dal tasto al primo byte. Il terminale manda già solo
ciò che cambia, e una fotografia con le differenze per riga è dello stesso
ordine.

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

L'eseguibile che fa da server è l'editor intero: 5,7 MB senza finestra né
terminale (nucleo, interprete, dati), 11,4 MB completo. Il completo fa da
server anche su una macchina senza grafica: al caricamento chiede solo libc,
libm e libgcc_s, e le librerie della finestra le apre quando apre una finestra
(verificato con `ldd`). Conta però la versione della glibc, come per la copia
di sé: la variante musl della release, senza finestra, è il server che gira
dappertutto. La configurazione di una sessione è quella della macchina
remota: `init.lisp`, plugin, temi, storia e file recenti di là.

#ref-table(
  columns: (4.6cm, 1fr, 1fr),
  header: ([], [Al disco], [Allo schermo]),
  [un tasto], [nessun giro di rete], [un giro, più circa 1,5 ms],
  [aprire, salvare, cercare], [un giro, più i byte del file], [nessuna rete: passa solo lo schermo],
  [il nucleo e i moduli], [primitive, nomi, eshell e lsp toccati], [un front-end nuovo, nessun modulo toccato],
  [una rete che cade], [la connessione si riapre; shell e server LSP ripartono], [la sessione resta: buffer, shell, server LSP, compilazioni],
  [file locali e remoti insieme], [sì, nella stessa sessione], [no: due sessioni],
  [configurazione e storia], [quelle di qui], [quelle della macchina remota],
  [sull'altra macchina], [l'agente, installato dall'editor], [rsedit, installato, o copiato dal client per lo stesso sistema],
  [versioni diverse], [l'agente si sostituisce], [il protocollo dello schermo resta compatibile],
)

Dieci decisioni:

+ *Fotografie strutturate, non i byte di un terminale.* Una sessione remota
  deve poter apparire nel terminale e nella finestra. Mandare l'output della
  TUI è ciò che `ssh dev rsedit` fa già; la fotografia porta anche i menu, le
  facce e gli appunti, e la finestra grafica la sa disegnare. Il costo è un
  formato in più da tenere, `screen/`. Scartato: il flusso del terminale, che
  solo un terminale sa leggere, con le sessioni affidate a tmux.
+ *Niente eco predetta.* Su una rete lenta l'eco di un tasto si sente. mosh
  mostra subito il carattere scritto e lo corregge dopo; qui ogni tasto è un
  comando Lisp --- vim in Normal, electric-pair, overwrite --- e una
  predizione sbagliata sarebbe frequente. Il costo è un giro per tasto.
  Scartato: predire l'eco; sulle reti lente c'è il taglio al disco.

+ *Il server è un front-end.* Una sessione remota deve tenere l'editor intero
  sull'altra macchina, ma il nucleo non deve sapere di essere remoto.
  `src/server/` usa quindi solo la superficie pubblica di `rsedit_core`, come
  la TUI e la finestra; del nucleo sono cresciuti solo `screen/`, i tipi sul
  filo, e `paths.rs`, la directory dei socket. Il costo è che ciò che la
  finestra chiede all'editor --- i menu, lo stato che legge in Lisp ---
  viaggia come richieste e come `FrontEndState`. Scartato: un server dentro il
  nucleo, che gli darebbe un protocollo e un socket che nessun altro usa.
+ *Sempre l'ultima fotografia.* Su una rete lenta una coda di fotografie
  mostra un passato sempre più lontano. Ogni client ha al più una fotografia in
  volo; quando la conferma arriva riceve lo stato di adesso, e gli stati in
  mezzo li salta. Gli eventi invece non si perdono mai: il lettore li passa
  tutti, nell'ordine, e ciò che una fotografia dice una volta sola resta in
  debito finché non parte. Il costo è una fotografia tenuta per client, in
  volo e confermata (un `Arc` quando è quella della sessione), e lo schermo
  che salta degli stati. Scartato: una coda di fotografie; perdere gli appunti
  e i menu di una fotografia saltata.
+ *Un socket Unix, non una porta.* Solo l'utente deve potersi attaccare. Il
  socket sta in una directory `0700` controllata (@directory), e da un'altra
  macchina ci si arriva con ssh, che ha già autenticato. Il costo è che su
  Windows le sessioni non ci sono, e che il percorso di un socket ha un limite
  di 108 byte: i nomi hanno al più 32 caratteri. Scartato: una porta TCP con un
  gettone, come il server di VS Code, una superficie in più da difendere.
+ *Una dimensione per sessione.* L'editor ha un frame solo, e i client possono
  avere schermi diversi. La fotografia ha la dimensione del client che ha
  scritto per ultimo; gli altri la disegnano tagliata o con un margine. Il
  costo è un `resize` ogni volta che scrive un client diverso. Scartato: la
  dimensione del client più piccolo, che stringe tutti gli altri.
+ *Una vista per sessione, tab comprese.* Per la stessa ragione la tab
  scelta, le finestre, il focus e il prompt aperto sono della sessione, non
  del client: quando un client cambia tab, la cambia anche lo schermo degli
  altri (REM-3). Due client sulla stessa sessione sono due schermi della
  stessa persona, o una persona che ne guarda lavorare un'altra; chi vuole
  lavorare in due viste apre due sessioni, o due finestre nella stessa tab.
  Scartati: una tab per client nel server, alternando la vista a ogni evento
  e a ogni fotografia, che chiederebbe una fotografia per client, eseguirebbe
  gli hook delle finestre a ogni alternanza e resterebbe comunque bloccata dal
  prompt, che è uno per l'editor; e frame veri nel nucleo, con finestre,
  focus e buffer corrente per client, un rifacimento di tutto ciò che oggi
  legge «la finestra con il focus».
+ *Un lettore e uno scrittore per client.* Un client che non legge riempie il
  suo socket, e una scrittura fatta dal ciclo fermerebbe l'editor per tutti.
  Ogni client ha quindi uno scrittore suo, a cui il ciclo passa byte già
  codificati: la coda resta corta, perché una sola fotografia è in volo. Il
  costo sono due thread per client. Scartato: scrivere dal ciclo con una
  scadenza, che taglierebbe una cornice a metà.
+ *Un trait per i due cicli.* Il client deve disegnare come il terminale e la
  finestra, con i loro menu, i tasti tradotti, la cattura del mouse e gli
  appunti. `tui_main` e `gui_main` sono quindi generici su `Backend`, e con
  `Local` fanno ciò che facevano. Il costo è un'interfaccia di quasi trenta
  metodi realizzata due volte, e risposte di `Remote` che non dicono nulla
  (`tick`, `drag_scroll_in`, `log_diagnostic`) o vengono da una fotografia
  prima (`prompt_open`). Scartato: due front-end nuovi, copie dei cicli di
  oggi, da correggere ogni volta in due posti.
+ *Il ponte avvia il server.* Attaccarsi da un'altra macchina non deve
  chiedere di aprire prima una shell là. Il ponte che ssh esegue avvia quindi
  `rsedit --server NOME` quando la sessione non c'è, da una shell di login e
  in una sessione di sistema sua, e aspetta il socket. Il costo è una shell di
  login a ogni avvio, con i suoi tempi, e una scadenza di dieci secondi che
  una shell molto lenta supera. Scartato: un errore che chiede di avviarla a
  mano; avviarla con l'ambiente di ssh, senza il `PATH` di un terminale.
+ *La copia di sé solo per lo stesso sistema.* rsedit va installato
  sull'altra macchina, e con 5,7--11,4 MB non si porta dentro come gli
  agenti. Se manca, e il sistema e l'architettura sono quelli del client, il
  client manda il proprio eseguibile con lo script degli agenti, che lo tiene
  in una directory per versione. Il costo è un eseguibile intero sulla rete la
  prima volta, e una copia che su Linux chiede una glibc non più vecchia di
  quella del client. Scartato: portare server per tutti i sistemi; farli
  scaricare dalla release, che chiede all'altra macchina la rete verso
  l'esterno.

== Le misure <remoto-misure>

Prese su un `sshd` locale, OpenSSH 9.6, chiavi ed25519. Il loopback toglie la
rete: ciò che resta è il costo di ssh. Su una rete vera si aggiunge un ritardo
per ogni giro, e tre o quattro per aprire una sessione.

#ref-table(
  columns: (7.2cm, 2.2cm, 1fr),
  header: ([Misura], [Valore], [Note]),
  [aprire una sessione, con l'autenticazione], [0,20 s], [processo `ssh` nuovo, handshake, chiave],
  [aprirla attraverso il master dell'utente], [0,011 s], [`ControlMaster=no` lo usa],
  [un messaggio piccolo, andata e ritorno, su una sessione aperta], [0,11 ms], [la media di 2 000],
  [un messaggio, in fila con altri 2 000], [0,5 µs], [ciò che costa senza aspettare la risposta],
  [ricevere 1,5 MB con `dd bs=1`], [0,7 s], [contro 0,2 con `cat`; una volta per versione],
  [`ssh -G`, la terna della connessione], [6 ms], [senza rete],
  [la fine del client vista dall'agente], [2 ms], [`KILL` a ssh],
)

Un messaggio su una sessione aperta costa mille volte meno che aprirne una, e
cento volte meno che passare da un master. Per questo la connessione si
tiene, le richieste vanno una dietro l'altra, e ciò che chiederebbe molti
giri si fa dall'altra parte. Il confronto, in giri di rete:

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

Le contromisure, in breve: una connessione sola; le richieste in fila; le
operazioni fatte dall'altra parte; una memoria breve per ciò che è sincrono
(@remoto-file); nessun ricodificare, perché il protocollo è binario e i
messaggi LSP passano come byte e si tagliano una volta sola, nell'editor; la
precedenza delle cornici piccole e una finestra del grosso pari al prodotto
di banda e ritardo (@remoto-agente); nessun thread in più, nell'editor, per
un processo remoto. Resta lenta una domanda sincrona senza memoria: costa un
giro sul thread dei comandi, e un ciclo che ne fa cento su una rete da 50 ms
ferma l'editor cinque secondi. Le domande per molti file, come `list-dir`
che dà già i generi, esistono per questo. Il taglio allo schermo rovescia i
conti: nessuna operazione attraversa la rete, e ogni tasto ne paga un giro
(@remoto-schermo).

== La sicurezza <remoto-sicurezza>

- *Nessuna porta aperta.* L'agente parla solo sullo stdin e sullo stdout di
  una sessione che ssh ha già autenticato, e le sessioni dello schermo su un
  socket Unix in una directory `0700`: sull'altra macchina non c'è un server
  in ascolto, né un gettone da proteggere.
- *Le chiavi degli host sono di OpenSSH.* L'editor non passa mai
  `StrictHostKeyChecking`: la domanda della prima volta si mostra intera, con
  l'impronta (@remoto-askpass), e una chiave cambiata fa fallire ssh, con il
  suo avviso nel log.
- *Le password* vanno dal prompt al socket del ponte come byte di un
  `Secret`, senza diventare stringhe Lisp; la cache scade come per ogni altra
  password.
- *Niente inoltri.* Né le porte di `~/.ssh/config` (`ClearAllForwardings`),
  né X11 (`ForwardX11=no`), né l'agente delle chiavi (`ForwardAgent=no`):
  un processo sull'altra macchina non usa le chiavi di qui, anche se la
  configurazione di ssh lo concede alle sessioni dell'utente.
- *L'agente installato* sta in una directory `0700` che porta la versione, si
  scrive con un temporaneo e un `mv`, e il saluto ne dice l'hash: un agente
  diverso da quello dell'editor, rovinato o di un'altra compilazione, si
  sostituisce prima di ogni richiesta. Gira con l'utente della sessione, come
  qualunque comando che quell'utente potrebbe dare.
- *Niente orfani.* Alla fine dello stdin, o dopo `SILENCE` senza cornici,
  l'agente ferma tutti i suoi processi ed esce.
- *Gli agenti vengono dall'eseguibile.* Nessun download: ciò che arriva
  sull'altra macchina è ciò che l'utente ha installato qui.

== Le scelte di fondo <remoto-scelte>

Le decisioni delle sezioni precedenti dicono come è fatta ogni parte; queste
dicono perché il lavoro remoto è fatto così.

+ *Due tagli, non uno.* Il problema è che le reti su cui si lavora sono
  diverse: lontane e lente, o vicine come una VM, WSL o un container. Il
  taglio al disco tiene il testo qui, e un tasto non aspetta mai la rete; il
  taglio allo schermo tiene tutto di là, e le operazioni pesanti non
  attraversano la rete e la sessione sopravvive al client. Il costo sono due
  strade da tenere, che condividono ssh, le cornici e le regole dei socket.
  Scartati: sceglierne uno solo, che lascerebbe scoperto l'altro caso; il
  solo `ssh dev rsedit`, che è già un taglio allo schermo, ma senza la
  finestra e con le sessioni affidate a tmux.
+ *Non un disco montato.* Con sshfs i file remoti sarebbero, per l'editor,
  file di qui, e non ci sarebbe niente da scrivere. Ma ogni `stat` e ogni
  lettura sarebbe un giro, un server LSP che indicizza un progetto lo
  leggerebbe tutto attraverso la rete, e la shell e il server girerebbero
  qui, lontano dal progetto; e sshfs chiede FUSE, che macOS e Windows non
  hanno da sé. Il costo è tutto questo capitolo. Scartato: sshfs.
+ *OpenSSH del sistema, non SSH in Rust.* Oltre a ciò che dice la decisione
  della connessione (@remoto-connessione): i difetti di sicurezza di ssh li
  corregge chi aggiorna il sistema, e ssh sa già usare una chiave FIDO o
  Kerberos. Scartati: `russh`, che porta un runtime asincrono e una pila
  crittografica, decine di crate da seguire; `ssh2`, che porta libssh2 e
  OpenSSL in C, e un eseguibile che non è più tutto ciò che c'è da copiare.
+ *Un agente, non comandi di shell.* Mandare a una shell remota un comando
  per operazione e leggerne l'output, come TRAMP, non chiede di installare
  nulla; ma ogni operazione è un giro e un testo da interpretare, i file
  binari passano in base64, e le regole sono quelle di `find`, `grep` e
  `stat` di quella macchina, diverse da una all'altra. L'agente fa ogni
  operazione in un giro, con le regole dell'editor. Il costo è un eseguibile
  da costruire per ogni sistema e da installare la prima volta. Scartato
  anche SFTP da solo: non avvia processi, e una risalita o una visita
  restano un giro per directory; è il candidato per un modo senza agente
  (@remoto-aperto).
+ *Un eseguibile piccolo e statico, non l'editor.* Il problema è che cosa
  mandare all'altra macchina perché esegua le operazioni. `current_exe()`
  dell'editor costerebbe molte volte di più, con la finestra dentro,
  servirebbe solo lo stesso sistema, e collegato alla glibc di oggi non
  partirebbe su una macchina più vecchia. `rsedit-agent` collega del nucleo
  solo ciò che `serve_agent` chiama, statico con musl su Linux. Il costo è un
  eseguibile in più per ogni sistema, che costruisce il job `agents` della CI
  (@remoto-distribuzione). Scartato: l'editor intero, che resta il server del
  taglio allo schermo.
+ *Canali nostri, non un ssh per processo.* Con il master di `ControlMaster`
  ogni processo potrebbe essere un `ssh` a sé, 11 ms per aprirlo; ma il
  master c'è solo su Unix, ogni processo avrebbe un client ssh in più, e una
  risalita resterebbe un comando. I canali del protocollo vanno ovunque vada
  ssh. Il costo sono le finestre e le code nostre (@remoto-agente). Scartato:
  un ssh per processo; creare un master dell'editor.
+ *Il nome alla TRAMP.* `/ssh:HOST:/percorso` è un nome di file come gli
  altri: si scrive in `C-x C-f`, si completa, si salva nella storia e tra i
  file recenti, e ogni primitiva lo accetta senza argomenti nuovi. Il costo
  sono le funzioni dei nomi con un ramo remoto (@nomi-file). Scartati: un URI
  `ssh://HOST/percorso`, che nessuno scrive in un prompt di file; un tipo
  nuovo per i nomi, che cambierebbe ogni firma che oggi prende una stringa.
+ *Le copie di recupero restano qui.* Servono proprio quando la rete non c'è,
  e non devono costare un giro a ogni salvataggio automatico. Il costo è che
  la copia di un file remoto non è sulla sua macchina. Scartato: scriverle
  accanto al file, di là.
+ *Nel nucleo, non in un plugin.* Il lavoro remoto cambia il significato
  delle primitive del nucleo --- dove si legge un file, dove parte un
  processo --- e un plugin, una cartella di moduli Lisp, non può
  intercettarle; un plugin in Rust caricato a run time chiederebbe
  un'interfaccia binaria stabile che Rust non ha. L'interprete non cambia:
  `risp` non sa nulla del remoto. La parte che si può sostituire --- i
  comandi, l'elenco, gli host della configurazione --- sta in `remote.lisp`.
  Il costo è un nucleo più grande. Scartato: un plugin nativo.
+ *Le sessioni che sopravvivono sono del taglio allo schermo.* Un agente che
  restasse vivo dopo una caduta dovrebbe ritrovare canali, processi e
  richieste a metà, e l'editor non saprebbe che cosa è successo nel
  frattempo. Il server di @remoto-schermo tiene l'editor intero, e
  riattaccarsi è il suo modo normale di lavorare; l'agente resta senza stato,
  e finisce con la connessione. Il costo è che una caduta, nel taglio al
  disco, ferma shell e server LSP. Scartato: un agente che sopravvive alla
  connessione.

== Ciò che resta aperto <remoto-aperto>

Ciò che non è ancora provato, o non è ancora deciso.

- *Il client su Windows.* Le domande di ssh passano dal socket Unix del
  ponte, che su Windows la libreria standard non ha: un socket TCP su
  `127.0.0.1` con un gettone casuale nell'ambiente dell'helper. Da provare
  che `SSH_ASKPASS` e `SSH_ASKPASS_REQUIRE` valgano in Win32-OpenSSH. Le
  sessioni dello schermo su Windows chiederebbero lo stesso socket.
- *Il Mac.* Che un agente scritto da `dd` in una sessione ssh non abbia
  l'attributo di quarantena, e che Gatekeeper non lo fermi.
- *Windows remoto.* Quale shell risponda con `DefaultShell` impostato a
  PowerShell, e come si scrive lì il comando; un agente per Windows su ARM.
- *Le versioni di Zig.* cargo-zigbuild segue Zig da vicino: ogni quanto
  aggiornare la coppia di `scripts/agents-requirements.txt`.
- *I nomi che non sono UTF-8* sull'altra macchina: il protocollo li porta
  come byte, ma un nome dell'editor è una stringa UTF-8. Come mostrarli e
  come aprirli va deciso insieme per i file di qui.
- *I testi delle domande di ssh.* La domanda sulla chiave di un host si
  riconosce dal testo, provato con OpenSSH 9.6; i testi delle altre versioni
  vanno raccolti nei test del ponte.
- *Un `.bashrc` lento* allunga ogni connessione e la lettura dell'ambiente di
  login: quanto aspettare prima di arrendersi, e se dirlo all'utente.
- *L'eco su reti vere.* L'eco di un tasto nel taglio allo schermo va misurata
  su una rete locale, sul Wi-Fi di casa e su una rete mobile.
- *La password nella finestra.* Il client grafico usa `BatchMode=yes`: chiavi
  e agente delle chiavi, l'askpass del sistema, o una finestra di dialogo del
  client.
- *La configurazione di qui in una sessione remota.* Portare il proprio
  `init.lisp` sul server all'avvio, e che cosa fare quando la macchina remota
  ne ha uno suo.
- *Due client di dimensioni diverse.* La regola dell'ultimo che scrive va
  vista nell'uso, con il portatile e il fisso attaccati insieme.
- *L'editor per le glibc vecchie.* Con cargo-zigbuild il target
  `x86_64-unknown-linux-gnu.2.17` ha dato un eseguibile che chiede al più la
  glibc 2.16. Se la finestra si collegasse così, la variante musl della
  release potrebbe sparire. Non è provato.
- *Dopo, e solo se servirà:* un modo senza agente sopra SFTP, per le macchine
  senza un agente (FreeBSD, ARM a 32 bit) o su cui non si può eseguire nulla;
  `inotify` per la sorveglianza; altri metodi che portano a una shell POSIX
  con stdin e stdout puliti --- `docker exec -i`, `podman`, `sudo`, `wsl` ---
  che si aggiungerebbero come dati, una riga di comando per metodo, con lo
  stesso agente.

// ===========================================================================
= Il terminale <terminale>
// ===========================================================================

Un emulatore di terminale fa dell'output di un programma ciò che ne farebbe un
terminale: i byte che scrivono una shell, vim o less diventano testo in una
griglia, colori, movimenti del cursore, risposte. Il meccanismo sta in
`term/`, che come `text/` e `host/` non sa nulla dell'editor e non usa nulla
di ciò che viene dopo nella mappa (@panoramica-editor). `term/` ha il
parser, la griglia, la semantica di xterm, le risposte e gli eventi, la
codifica dell'input, e la lettura degli stessi byte per un buffer di righe
(@term-righe). Il pty su cui gira il programma sta in `host/`
(@term-pty), ciò che il programma disegna lo schermo dell'editor lo sa dire
(@term-schermo), e l'editor vi fa girare un programma con `term-start`
(@term-editor) e lo disegna nella finestra (@term-disegno), anche su
un'altra macchina (@term-remoto).

Quattro decisioni reggono tutto il capitolo:

+ *Il meccanismo in Rust, le regole in Lisp.* Il Lisp a ogni byte resta
  sotto 1 MB/s, e a ogni sequenza farebbe aspettare secondi un
  `git log --color`. In Rust stanno il pty, il parser, la griglia, la
  semantica, le risposte e la codifica dell'input; in risp ciò che è una
  scelta: i tasti, le shell, gli eventi, il modo copia (@mod-term). Costo:
  ciò che sta in Rust non si cambia da `init.lisp`. Scartato: il Lisp a ogni
  sequenza, per le misure (@term-misure); rendere prima più veloce risp, che
  è un progetto a sé.
+ *La griglia è la verità.* Lo schermo, quello alternativo e lo scrollback
  stanno in celle, e la finestra le disegna; il testo del buffer non ne è una
  copia (@term-editor). Costo: la ricerca e la selezione dell'editor passano
  dal modo copia. Scartato: un buffer di testo con overlay, che perde la
  griglia esatta e fa di ogni aggiornamento una modifica al testo; una vista
  che si comporti da buffer (`BufferTrait`), impossibile perché
  `EditorState<B>` ha un solo tipo di buffer.
+ *xterm come riferimento.* È il terminale che gli altri imitano e che i
  programmi cercano con `TERM=xterm-256color`, e vttest ed esctest lo
  misurano. Costo: ciò che altri fanno e xterm no, come il reflow
  (@term-griglia), si decide a parte. Scartato, per ora: la grafica (sixel,
  kitty).
+ *Il pty scritto qui.* Per sistema sono poche funzioni (@term-pty), come il
  parser è poche centinaia di righe (@term-parser). Costo: le differenze tra
  glibc, musl, macOS e Windows sono nostre da seguire. Scartato:
  `portable-pty`, 18 crate su Unix e 25 su Windows, con un modello dei
  processi che duplica `host/process.rs`; `alacritty_terminal`, 11~700 righe
  e da 33 a 43 crate, con una semantica e una griglia sue.

== Il parser <term-parser>

`term/parser.rs` è la macchina a stati che Paul Williams ha disegnato per i
terminali DEC, scritta a mano. `Parser::advance` riceve i byte di una lettura,
che continuano quelli della precedente, e consegna a un `Perform` ciò che
dicono, nell'ordine in cui lo dicono. Lo implementano `Terminal`, la
semantica di xterm (@term-semantica), e i test.

#ref-table(
  columns: (3.2cm, 1fr),
  header: ([Metodo], [Che cosa riceve]),
  [`print`], [un tratto di testo, intero: i caratteri tra due controlli, fin dove la lettura li ha portati; nessuno è un controllo],
  [`execute`], [un controllo C0 tranne ESC: BEL, BS, HT, LF, CR e gli altri; anche CAN e SUB, dopo che hanno annullato la sequenza in corso],
  [`esc_dispatch`], [`ESC` intermedi finale, come `ESC ( B`; anche il `\` di ST, dopo la stringa che chiude],
  [`csi_dispatch`], [`CSI` parametri intermedi finale; il segno privato, come il `?` di `CSI ? 1049 h`, è tra gli intermedi],
  [`osc_dispatch`], [la stringa di un OSC, intera e come è arrivata (`0;titolo`), e se l'ha chiusa BEL o ESC],
  [`dcs_dispatch`], [l'intestazione di un DCS e la sua stringa, intera],
)

Gli stati sono quelli di Williams: il testo (_ground_), ESC e i suoi
intermedi, l'intestazione di un CSI o di un DCS --- all'inizio, nei
parametri, negli intermedi, o malformata, letta fino alla fine e lasciata
cadere ---, la stringa di un DCS, quella di un OSC, e quella di SOS, PM e APC,
letta fino alla fine e ignorata. Ciò che fanno tutti è in un posto solo: CAN e
SUB annullano, ESC chiude la stringa in corso e ricomincia. DEL si ignora,
tranne nella stringa di un OSC, dove è un byte come gli altri. I parametri
sono `Params`: numeri tra `;`, ciascuno con i suoi sottoparametri dopo `:`
(`38:2::255:128:0` è un parametro di sei numeri); un numero che manca vale 0,
e uno oltre 65535 vale 65535.

Sette decisioni:

+ *A mano.* Un parser fatto c'era: `vte`, quello di Alacritty. Consegna però
  un carattere alla volta, e non lascia decidere che cosa fare di un C1, di
  CAN in una stringa, di una stringa troppo lunga. Costo: il parser e i suoi
  test sono codice nostro. Scartato: `vte` a runtime, un `print` per
  carattere e meno controllo, per circa 830 righe risparmiate.
+ *Il testo a tratti interi.* Il testo semplice è quasi tutto ciò che arriva,
  e un `print` per carattere costerebbe una chiamata per byte. Il testo si
  legge fino al primo byte che non può esserne parte --- un C0, DEL, o 0xC2
  quando apre un C1 --- con una tabella di 256 voci, si controlla con
  `str::from_utf8` e va alla semantica come una `&str`: così la larghezza dei
  caratteri si potrà calcolare nello stesso passaggio che li scrive nella
  griglia. Misurato in release: circa 800 MB/s sul testo semplice, contro i
  100 MB/s che servono a parser, semantica e griglia insieme. Costo: un
  tratto spezzato tra due letture arriva in due `print`.
+ *L'UTF-8 spezzato.* Una lettura può finire a metà di un carattere: i suoi
  primi byte, al più tre, aspettano la lettura seguente, come fa
  `incomplete_tail` per i processi. Un carattere interrotto da un controllo,
  e ogni pezzo non valido, diventano un U+FFFD, come in
  `String::from_utf8_lossy`.
+ *I C1 non sono controlli.* In UTF-8 un byte da 0x80 a 0x9F è un pezzo di
  carattere: da solo si ignora, come i C1 scritti in UTF-8 (da U+0080 a
  U+009F), e non apre né chiude una sequenza; dentro una sequenza si salta.
  Scartato: eseguirli, come fa `vte`, che chiude un DCS a 0x9C, il terzo byte
  di `“`.
+ *Le stringhe intere, con un limite.* OSC e DCS arrivano interi: il parser
  tiene la stringa e la consegna alla fine, perché ciò che la semantica ne fa
  --- un titolo, gli appunti, una risposta a DECRQSS --- vuole tutta la
  stringa. Una stringa oltre `STRING_LIMIT`, un mega, si legge fino alla fine
  e si lascia cadere: un mega tiene gli appunti di OSC 52 fino a circa
  750 KB, e una stringa che non finisce non fa crescere la memoria; finita,
  il buffer torna a 4 KB. I parametri hanno un limite dello stesso genere: 32
  numeri, sottoparametri compresi, e due intermedi; una sequenza con di più
  si lascia cadere. L'OSC arriva com'è, senza dividerlo ai `;`: l'URI di
  OSC 8 ne può contenere. Costo: un DCS non arriva a pezzi, e sixel, che ne
  avrebbe bisogno, è fuori. Scartato: `hook`, `put` e `unhook` un byte alla
  volta, come in `vte`.
+ *CAN e SUB annullano.* In qualunque sequenza o stringa: non si consegna
  nulla, il controllo arriva a `execute` --- che cosa mostrare per SUB lo
  decide la semantica --- e si torna al testo. Scartato: consegnare l'OSC o
  il DCS che CAN interrompe, come fa `vte`.
+ *Il confronto con `vte`.* Un parser scritto a mano sbaglia nei casi che
  nessuno scrive a mano. `term_parser_tests` dà a tutti e due lo stesso mega
  di byte casuali da un seme fisso, uno su quattro scelto tra quelli delle
  sequenze, e vuole gli stessi eventi; questo parser li legge a pezzi di
  lunghezza casuale, `vte` in una volta. Prima del confronto si tolgono le
  differenze decise qui sopra: i `print` di seguito diventano uno; di `vte`
  si tolgono DEL come carattere, i C1 e le sequenze che segna da ignorare; di
  questo parser l'OSC si divide come lo divide `vte`, in al più 16
  parametri, e del DCS si tolgono i byte a 8 bit. CAN, SUB e 0x9C non sono
  tra i byte casuali: dove chiudono una stringa i due parser differiscono per
  decisione, e dopo un ESC gli eventi da soli non distinguono i casi. `vte` è
  solo una dipendenza dei test.

== La griglia <term-griglia>

`term/grid.rs` tiene le celle in cui il programma scrive: lo schermo
principale, quello alternativo, su cui disegnano i programmi a tutto schermo,
e lo scrollback, le righe uscite dall'alto dello schermo principale,
`SCROLLBACK_LINES` (10~000) se non si dice altro. `Grid` ha il cursore, la
regione di scorrimento e ciò che la semantica di xterm chiede: scrivere un
tratto di testo, sopra ciò che c'è o spingendolo a destra (`insert`), andare a capo, scorrere, inserire e cancellare caratteri e
righe, cancellare una parte della riga o dello schermo, passare all'altro
schermo, cambiare misura. Lo schermo alternativo si apre vuoto, e mentre si
vede lo scrollback non cambia. `term/style.rs` ha gli stili delle celle:
`Color`, il colore del terminale, uno dei 256 di xterm per indice o un RGB, e
`CellStyle`, con gli attributi dello schermo --- grassetto, attenuato, corsivo,
lampeggio, inverso, invisibile, barrato, lo stile della sottolineatura e il suo
colore. `StyleTable` tiene ogni stile una volta, per indice; lo 0 è quello
predefinito. Una cella cancellata prende lo sfondo dello stile in uso.

Otto decisioni:

+ *Celle di 8 byte.* Uno scrollback pieno a 200 colonne ha due milioni di
  celle: con lo stile in ogni cella, una ventina di byte, passerebbe i 40 MB.
  Una cella tiene il carattere, l'indice del suo stile in 16 bit e tre bit: la
  testa di un carattere largo, la sua coda, l'a capo morbido. Le prime due
  insieme segnano la cella che un carattere largo lascia vuota in fondo a una
  riga, quando non ci sta e va alla seguente. Un test vuole che una cella
  stia in 8 byte. Costo: la tabella si riempie a 65~536 stili; allora si
  tolgono quelli che nessuna cella usa e si rinumerano gli altri, con una
  passata su tutte le celle, e se li usano tutti lo stile nuovo diventa quello
  predefinito. Scartato: lo stile in ogni cella.
+ *I caratteri combinanti fuori dalla cella.* Un carattere di larghezza zero
  si attacca alla cella prima del cursore, o alla coda di un carattere largo
  la sua testa, e sta nella riga, in un elenco per colonna, al più 64 byte per
  cella perché un flusso di accenti non faccia crescere la memoria. Una riga
  che non ne ha non paga nulla. Costo: inserire, cancellare e ricomporre le
  righe spostano anche l'elenco. Scartato: una stringa per cella, un'allocazione
  dove quasi sempre basta un carattere.
+ *L'a capo morbido quando arriva il carattere dopo.* Scrivere nell'ultima
  colonna lascia il cursore lì, con l'a capo in sospeso; il bit sull'ultima
  cella si mette solo se arriva un altro carattere, come in xterm: un
  programma che scrive fino al margine e poi va a capo da sé non ha diviso
  nulla. Costo: come in Alacritty, riscrivere l'ultima cella toglie il bit, e
  la riga non si ricompone più con la seguente.
+ *Lo scrollback ad anello.* Una `VecDeque` di righe: a ogni riga che esce
  dall'alto, se lo scrollback è pieno, la più vecchia se ne va. Esce dall'alto
  una riga dello schermo principale quando la regione di scorrimento comincia
  dalla prima riga; lo schermo alternativo e le regioni più basse non tengono
  nulla. La riga entra copiata senza gli spazi finali nello stile
  predefinito, e quella dello schermo si svuota, copiando un blocco di celle
  vuote, e resta. Quando lo scrollback è pieno la copia va nelle celle della
  riga più vecchia, che se ne va: si allocano solo se sono troppo poche, e si
  accorciano se sono troppe. Costo: un'allocazione per riga uscita finché lo
  scrollback non è pieno, e sempre la copia di una riga in memoria che la
  cache non ha più, il grosso di ciò che lo scrollback costa. Scartato: un
  anello di righe larghe quanto lo schermo, allocato una volta, che terrebbe
  dall'inizio i 16 MB e gli spazi; dare allo scrollback la riga dello schermo
  senza copiarla, che lascerebbe da riempire di celle vuote, nella stessa
  memoria fredda, la riga che prende il suo posto.
+ *Le righe danneggiate.* Ogni riga ha un bit che si accende quando cambia, e
  `take_damage` dà le righe accese e le spegne: la fotografia rilegge solo
  quelle. Costo: scorrere accende tutta la regione, anche se le righe si sono
  solo spostate.
+ *Il reflow.* Quando la larghezza cambia, le righe dello scrollback e dello
  schermo principale unite da un a capo morbido tornano linee, e si tagliano
  di nuovo alla larghezza nuova; il cursore segue la sua cella, o resta tante
  colonne oltre la fine della linea quante ne era. Le righe vuote sotto il
  cursore e sotto l'ultima scritta si perdono; lo schermo mostra le ultime
  righe e quella del cursore, e uno schermo più alto riprende righe dallo
  scrollback. Lo schermo alternativo si taglia o si allunga, e il programma
  lo ridisegna. `Reflow::ScrollbackOnly` è la forma per Windows: le righe
  sopra uno schermo più basso vanno nello scrollback come sono, lo scrollback
  si ricompone e lo schermo si taglia o si allunga, perché lo ridisegna
  ConPTY. Costo: un cambio di larghezza passa tutto lo scrollback, al più due
  milioni di celle; un cambio d'altezza sposta solo le righe. Scartato: come
  xterm, nessun reflow.
+ *La larghezza come lo schermo.* `char_cells` di `term/grid.rs` ripete la
  regola di quella di `ui/width.rs`: due celle per un ideogramma, nessuna per
  un accento combinante, una per il resto. `term/` non usa `ui/`, che viene
  dopo nella mappa; un test confronta le due su ogni carattere stampabile. La
  griglia ha almeno due colonne, perché un carattere largo ci stia.
  Scartato: `term/` che chiama `ui/width.rs`, contro la mappa.
+ *Un tratto di ASCII tutto insieme.* Scritte una alla volta, ogni cella
  cercava la sua larghezza e guardava i caratteri larghi e i segni: circa 140
  istruzioni per byte di testo semplice, contate con callgrind, due terzi in
  `Grid::print`, e meno dei 100 MB/s che servono (@term-misure).
  `Grid::print` scrive tutto insieme il tratto di ASCII stampabile che sta
  fino al margine, con un solo controllo dei caratteri larghi e dei segni ai
  suoi capi, quando non c'è l'inserimento né un a capo in sospeso; il resto
  passa da `put`, un carattere alla volta. Le istruzioni scendono a circa 68
  per byte. Costo: due strade per scrivere una cella, che un test tiene
  uguali; il testo a tratti di un carattere, come quello pieno di SGR, ci
  guadagna poco. Scartato: `opt-level = 3` al posto di `"s"` nel profilo di
  rilascio, che arriva a circa 104 ma rinuncia, per tutti i binari, gli
  agenti compresi, all'ottimizzazione per la dimensione.

== La semantica <term-semantica>

`term/terminal.rs` fa sulla griglia ciò che i byte dicono, come xterm.
`Terminal` è un terminale senza processo: tiene il parser, la griglia, lo
stile in uso, le tabulazioni, G0 e G1 e i modi, ed è il `Perform` del suo
parser; `Terminal::advance` riceve i byte di una lettura. Dove i terminali non
sono d'accordo si fa come xterm: CUU e CUD si fermano al margine della regione
di scorrimento se il cursore parte dentro di essa o oltre quel margine, IL e
DL fuori dalla regione non fanno nulla e dentro portano il cursore alla prima
colonna, ED, EL ed ECH tolgono l'a capo in sospeso, HT nell'ultima colonna
non lo tocca, DECSTBM porta il cursore all'origine e lascia stare una regione
di meno di due righe.

#ref-table(
  columns: (2.6cm, 1fr),
  header: ([Famiglia], [Che cosa]),
  [C0], [BS, HT, LF, VT e FF, CR, SO e SI],
  [ESC], [DECSC e DECRC, IND, NEL, RI, HTS, RIS, DECALN; DECKPAM e DECKPNM (`ESC =` e `ESC >`); G0 e G1 con `ESC (` e `ESC )`: ASCII (`B`) o la grafica DEC per le linee (`0`)],
  [CSI], [CUU, CUD, CUF, CUB, CNL, CPL, CHA, HPA, HPR, VPA, VPR, CUP e HVP; ED (con 3 svuota lo scrollback), EL, ECH; ICH, DCH, IL, DL; SU e SD; DECSTBM; TBC, CHT, CBT; REP],
  [SGR], [gli attributi e i loro contrari; 16 colori, 256 e il truecolor, con `;` (`38;5;208`) o con i sottoparametri (`38:2::255:128:0`); la sottolineatura, da `4:0` a `4:5` e 21, e il suo colore con 58 e 59],
  [I modi], [IRM (4) e LNM (20); DECCKM (1), DECOM (6), DECAWM (7), DECTCEM (25), DECNKM (66); gli schermi alternativi 47, 1047 e 1049; il mouse 1000, 1002, 1003, con 1006; il focus 1004; l'incolla tra parentesi 2004; l'output sincronizzato 2026],
  [Il cursore], [DECSCUSR: blocco, sottolineatura o barra, fisso o lampeggiante],
)

I modi che l'input e il disegno leggono sono in `Modes`, che dà
`Terminal::modes`: DECCKM, LNM, DECTCEM, la forma del cursore, 2004, 1004, il
mouse, 2026 e il tastierino. Le risposte, BEL, gli OSC e i DCS non cambiano la
griglia, se non per i collegamenti di OSC 8 (@term-eventi). Fuori: gli altri insiemi di caratteri, i margini
sinistro e destro, DECCOLM, `CSI s` e `CSI u`.

I test d'oro sono in `tests/term_golden/`, scritti a mano uno per famiglia
o registrati da un programma (@term-misure): i byte in
`NOME.bytes` e la griglia attesa in `NOME.grid`, un dump che si legge. La
prima riga dà la misura del terminale; seguono il cursore, con l'a capo in
sospeso e la forma, i modi accesi, lo schermo mostrato, le righe dello
scrollback e dello schermo tra due `|`, con `+` dopo quelle che il margine ha
tagliato, e gli stili, a tratti di celle. Il formato è descritto da `dump`, in
`term_terminal_tests`. I byte si leggono tutti insieme e poi uno alla volta, e
il dump dev'essere lo stesso.

Sei decisioni:

+ *Il parser dentro il terminale.* `Parser::advance` vuole un `Perform`
  mutabile, e il `Perform` è il terminale che tiene il parser. Per una
  lettura `advance` toglie il parser dal terminale, con `mem::take`, e ce lo
  rimette dopo. Costo: lo spostamento di un parser a ogni lettura, qualche
  centinaio di byte. Scartato: il parser fuori dal terminale, che ogni
  chiamante dovrebbe portarsi dietro; la semantica in una struttura a parte,
  un passaggio in più per ogni campo.
+ *DECAWM e IRM nella griglia.* In xterm un carattere che arriva con l'a capo
  in sospeso va alla riga seguente, e con IRM spinge a destra ciò che trova
  lì; l'a capo lo fa solo `Grid::print`. Per questo IRM è `insert`, un campo
  di `Grid` come `autowrap`, e `print` inserisce da sé, dopo l'a capo. Costo:
  due modi stanno nella griglia, gli altri in `Terminal`. Scartato: un ICH
  prima di ogni carattere, che toglie l'a capo in sospeso e scriverebbe
  sull'ultima colonna invece che sulla riga dopo.
+ *DECSC per schermo, con l'a capo in sospeso.* DECSC tiene il cursore, l'a
  capo in sospeso, lo stile, DECOM, G0 e G1 e quale dei due è in uso; come in
  xterm ce n'è una copia per schermo, e 1049 usa quella dello schermo
  principale: un programma a tutto schermo che usa DECSC non tocca il cursore
  della shell. DECRC senza un DECSC va all'origine, nello stile predefinito.
  Costo: `Grid::set_cursor`, che rimette anche l'a capo in sospeso. Scartato:
  una copia sola.
+ *REP ripete il carattere com'è arrivato.* Come in xterm, REP passa l'ultimo
  carattere scritto per l'insieme in uso adesso: `ESC ( 0`, `q`, `ESC ( B`,
  `CSI 3 b` scrivono `─qqq`. Un controllo C0 lo dimentica; una sequenza no,
  perché tra il carattere e REP può venire un SGR. Costo: un carattere da
  cercare in fondo a ogni tratto di testo. Scartato: ECMA-48 alla lettera,
  che vuole REP subito dopo il carattere.
+ *RIS lascia lo scrollback.* RIS riporta all'inizio lo schermo, i modi, lo
  stile, la regione, le tabulazioni, G0 e G1 e i cursori salvati, ma non lo
  scrollback: è la storia dell'utente, e chi la vuole togliere ha
  `CSI 3 J`. Costo: dopo `reset` lo scrollback ha ancora ciò che c'era.
  Scartato: svuotarlo.
+ *Le griglie d'oro scritte a mano.* Una griglia attesa che scrive il codice
  che la controlla conferma ciò che il codice fa, giusto o sbagliato. I file
  `.grid` si scrivono a mano, da ciò che farebbe xterm, e nessun comando li
  riscrive. Costo: un flusso nuovo vuole la sua griglia scritta a mano.
  Scartato: un modo che rigenera le griglie dal codice.

== Risposte ed eventi <term-eventi>

Certe sequenze sono domande, e il programma aspetta la risposta prima di
andare avanti; altre sono notizie per l'editor, non per lo schermo.
`Terminal` risponde da sé, in una coda di byte che `Terminal::take_responses`
dà da scrivere al programma; le notizie le mette in una coda di `Event`, che
dà `Terminal::take_events`. Chi legge il pty svuota l'una e l'altra dopo ogni
lettura.

#ref-table(
  columns: (3.4cm, 1fr),
  header: ([Domanda], [Risposta]),
  [DSR 5 e 6], [`CSI 0 n`; `CSI riga ; colonna R`, da 1, con DECOM la riga dalla regione; `CSI ? 6 n` risponde con `?`],
  [DA1, `CSI c`], [`CSI ? 62 ; 22 c`: un VT220 con i colori],
  [DA2, `CSI > c`], [`CSI > 1 ; versione ; 0 c`, la versione di `rsedit_core` come `MMmmpp`],
  [DECRQM, `CSI ? n $ p`], [`CSI ? n ; s $ y`, con 1 acceso, 2 spento, 0 sconosciuto; lo stesso senza `?` per IRM e LNM],
  [XTVERSION, `CSI > q`], [`DCS > | rsedit(versione) ST`],
  [OSC 4, 10 e 11 con `?`], [`rgb:rrrr/gggg/bbbb` dalla `Palette`, chiusa come la domanda, da BEL o da ST],
)

`Palette`, in `style.rs`, ha i 16 colori del tema, il primo piano e lo
sfondo, e dà l'RGB di ognuno dei 256 di xterm; la dà al terminale
`Terminal::set_palette`, e per default è quella di xterm, chiaro su nero.
`term-start` gli dà i 16 del tema, o quelli di `term-palette` al loro posto,
con il colore 7 per primo piano e lo 0 per sfondo, come in xterm
(@term-editor).

#ref-table(
  columns: (2.4cm, 2.2cm, 1fr),
  header: ([Evento], [Sequenza], [Che cosa porta]),
  [`Title`], [OSC 0 e 2], [il titolo],
  [`Directory`], [OSC 7], [l'host e il percorso, decodificato, di un URI `file://`],
  [`Hyperlink`], [OSC 8], [l'URI del collegamento che comincia; le celle scritte finché non finisce lo portano in `CellStyle::link`, e `Terminal::link` ne dà l'URI],
  [`Clipboard`], [OSC 52], [i destinatari, come `c` o `p`, e il testo decodificato dal base64; `None` se il programma chiede gli appunti],
  [`Prompt`], [OSC 133], [`A`, `B`, `C`, o `D` con lo stato del comando; dopo `A` la prima cella scritta porta `CellStyle::prompt`],
  [`Bell`], [BEL], [],
  [`Eval`], [OSC 51 `E`], [la chiamata, come in vterm],
  [`Sequence`], [gli altri OSC e DCS], [`]` e la stringa di un OSC, `P` e il resto di un DCS; anche OSC 4, 10 e 11 che cambiano un colore],
)

Che cosa l'editor fa di un evento, e quali appunti e quali chiamate permette,
non è di `term/`.

Sei decisioni:

+ *Le risposte in una coda.* Il programma aspetta la risposta, e ConPTY
  chiede `ESC[6n` all'avvio: non può aspettare il Lisp. `Terminal` scrive le
  risposte in una coda di byte, nell'ordine delle domande, e chi legge il pty
  le scrive subito, dallo stesso thread. Costo: il terminale non scrive da sé,
  e chi lo usa deve svuotare la coda a ogni lettura. Scartato: un `Write`
  dentro `Terminal`, che lo legherebbe al pty e ai suoi errori.
+ *La coda degli eventi perde i più vecchi.* Un programma può mandare eventi
  più in fretta di quanto l'editor li prenda, come un ciclo di `printf '\a'`.
  La coda tiene al più `EVENT_LIMIT` eventi, 1024, e `EVENT_BYTES` di testo,
  4 MB; oltre, i più vecchi si perdono: il titolo e la directory che contano
  sono gli ultimi. Costo: un evento perso non torna, anche un appunto dietro
  mille campanelli. Scartato: perdere i nuovi, che lascerebbe all'editor un
  titolo vecchio; una coda senza limite.
+ *Il collegamento nello stile.* Una cella ha un carattere, l'indice del suo
  stile e tre bit. Il collegamento di OSC 8 è `CellStyle::link`, un numero da
  1; gli URI stanno in una tabella del terminale, uno per id e URI, al più
  4096, di al più 2083 byte. Il collegamento non è un attributo di SGR: SGR 0
  e DECRC lo lasciano com'è. Costo: uno stile in più per ogni collegamento
  usato; la tabella non si svuota, e oltre il 4096° le celle non si segnano,
  anche se l'evento arriva. Scartato: un campo nella cella, che la farebbe più
  grande per tutte; tratti per riga, come i segni combinanti, che lo
  scorrimento e il reflow dovrebbero spostare.
+ *Il prompt nello stile, come il collegamento.* Il modo copia va da un
  prompt all'altro, e i prompt salgono nello scrollback e si spostano con il
  reflow. Dopo OSC 133 `A` la prima cella scritta ha lo stile della penna
  con `CellStyle::prompt`; la penna resta com'era, e SGR non c'entra.
  Costo: uno stile in più per ogni prompt sullo schermo; un prompt che
  comincia senza scrivere, solo spostando il cursore, si segna dove scrive.
  Scartato: un elenco di righe nel `Terminal`, che lo scorrimento, il taglio
  dello scrollback e il reflow dovrebbero tenere al passo.
+ *Gli appunti con un limite loro.* Il parser accetta stringhe fino a un
  megabyte, per tutti gli OSC. Il testo di OSC 52, decodificato, ne ha al più
  `CLIPBOARD_LIMIT`, 512 KB: oltre, la sequenza si scarta intera, senza
  evento, come una che non è base64. Costo: un appunto più lungo non arriva,
  e il programma non lo sa. Scartato: troncarlo, che metterebbe negli appunti
  un testo che nessuno ha copiato.
+ *Le sequenze non gestite sono OSC e DCS.* Il modulo può volere ciò che il
  nucleo non conosce, come le notifiche di OSC 9 e 777. Ogni OSC e DCS non
  gestito è un `Sequence`, con il suo testo; un CSI o un ESC sconosciuto
  cade. Costo: dei CSI sconosciuti il Lisp non sa nulla; i parametri mancanti
  di un DCS tornano come 0. Scartato: anche i CSI, molti e frequenti, che
  riempirebbero la coda.

== L'input <term-input>

`term/input.rs` fa dei tasti, dell'incolla, del mouse e del focus i byte che
il programma legge, come xterm, secondo i `Modes` del terminale: `key`,
`paste`, `mouse` e `focus` danno i byte, nessuno se il modo non li vuole.

#ref-table(
  columns: (3.4cm, 1fr),
  header: ([Ingresso], [Byte]),
  [Un carattere], [il suo UTF-8; con Ctrl il controllo di xterm: da `@` a `_`, le lettere, lo spazio e `2` danno da NUL a US, da `3` a `7` da ESC a US, `8` e `?` DEL, `/` US; gli altri restano],
  [Return, Tab, Backspace, Esc], [CR, CR LF con LNM; HT, `CSI Z` con Shift; DEL, BS con Ctrl; ESC],
  [Alt], [un ESC davanti ai byte di un carattere e dei quattro tasti sopra],
  [Frecce, Home, End], [`CSI` e la lettera, `ESC O` con DECCKM; con i modificatori `CSI 1 ; m` e la lettera, dove m è 1, più 1 per Shift, 2 per Alt e 4 per Ctrl: Ctrl con la freccia su è `ESC[1;5A`],
  [Ins, Canc, Pag], [`CSI 2 ~`, `3`, `5`, `6`; con i modificatori `CSI n ; m ~`],
  [F1–F12], [F1–F4 `ESC O P`–`S`, con i modificatori `CSI 1 ; m P`; F5–F12 `CSI 15 ~`–`24 ~`; da F13 a F63, F1–F12 con Shift, Ctrl, Ctrl e Shift, Alt, Alt e Shift, come nel terminfo di xterm],
  [Il tastierino], [i suoi caratteri; con DECKPAM, senza modificatori, `ESC O` e una lettera, `ESC O M` il suo Return],
  [L'incolla], [il testo con gli a capo come CR; con 2004 tra `ESC[200~` e `ESC[201~`, senza ESC],
  [Il mouse], [con 1000 premere, rilasciare e la rotella; con 1002 anche il trascinamento; con 1003 ogni movimento. Con 1006 `CSI < b ; x ; y M`, `m` al rilascio; senza, `CSI M` e tre byte, come X10],
  [Il focus], [con 1004 `ESC[I` e `ESC[O`],
)

Quattro decisioni:

+ *Tipi propri.* `term/` non usa nulla dell'editor, e il terminale distingue
  tasti che l'editor non distingue, come quelli del tastierino. `Key`,
  `Modifiers`, `Mouse`, `MouseAction` e `Button` sono di `input.rs`; chi
  esegue il terminale converte in essi `KeyEvent` e `MouseEvent`. Costo: due
  tipi per la stessa cosa, e una conversione. Scartato: `KeyEvent` in
  `term/`, contro la mappa dei moduli (`layering_tests`).
+ *L'incolla senza ESC.* Un testo incollato che contiene `ESC[201~`
  chiuderebbe l'incolla, e il resto il programma lo prenderebbe per tasti
  battuti. Con 2004 ogni ESC del testo si toglie. Costo: un ESC incollato non
  arriva. Scartato: togliere solo `ESC[201~`, che lascerebbe passare le altre
  sequenze.
+ *Gli a capo come CR.* Un a capo incollato è un Return: `\n` e `\r\n`
  diventano CR, con 2004 e senza, come in xterm. Costo: un programma non
  riceve mai un LF incollato. Scartato: il testo com'è, che un programma in
  modo raw, senza ICRNL, non prenderebbe per un Return.
+ *X10 tace oltre la cella 223.* X10 dice la cella in un byte, 32 più la
  cella da 1. Oltre la 223, il mouse non dà nulla. Costo: in un terminale
  largo, senza 1006, il programma non sente i clic oltre la colonna 223.
  Scartato: fermarli all'ultima cella, che darebbe un clic nel posto
  sbagliato; la codifica UTF-8 di 1005, che pochi programmi capiscono.

== Il pty <term-pty>

`host/pty.rs` apre un pty e vi fa girare un programma. `Pty::open` lo apre di
una misura; `spawn` vi avvia uno `Spec` in una sessione sua, con il pty per
terminale, e ne restituisce il `Process`; `output` e `input` sono ciò che il
programma scrive e ciò che legge, `resize` cambia la misura. Dello `Spec` non
legge `input`, `merged` e `leads`: le pipe e la sessione sono quelle del pty,
che ha un programma solo. La fine si sa in due tempi, come per le pipe:
`Output` dà 0 byte quando il terminale se n'è andato, poi `reap` dà lo stato.
Il programma si ferma, si aspetta e si registra con `remember_child_process`
come gli altri figli (@processi-figli). Due motori danno la stessa
interfaccia, `pty/unix.rs` e `pty/windows.rs`, con le dichiarazioni di `libc`
e di `windows-sys`, dipendenze di `rsedit_core` per sistema: costanti e
prototipi cambiano tra glibc, musl e macOS.

#ref-table(
  columns: (2.2cm, 1fr, 1fr),
  header: ([], [Unix], [Windows]),
  [Apertura], [`posix_openpt`, `grantpt`, `unlockpt`, `ptsname`; su Linux `IUTF8`, perché la cancellazione tolga un carattere e non un byte], [`CreatePseudoConsole`, cercata a runtime in `kernel32`, tra due pipe; sotto Windows 10 1809 `open` risponde `Unsupported`],
  [Avvio], [`Command`, con il lato del programma per stdin, stdout e stderr; nel figlio `setsid` e `TIOCSCTTY`], [`CreateProcessW` sospeso, con `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`, la riga di comando quotata per `CommandLineToArgvW`, l'ambiente in un blocco, nessun handle ereditato; nel Job Object, poi `ResumeThread`],
  [Processo], [`Process::Local`, un `Child`], [`Process::Job`: il processo e il suo Job Object],
  [Misura], [`TIOCSWINSZ`, che manda `SIGWINCH` al gruppo in primo piano], [`ResizePseudoConsole`],
  [Fine], [`EIO`, o 0 byte, quando nessuno ha più il lato del programma], [la pipe rotta, quando la ConPTY si chiude],
  [`^C` scritto], [`SIGINT` al gruppo in primo piano, dalla disciplina di linea], [`CTRL_C_EVENT`, da ConPTY],
  [Arresto], [`TERM`, `CONT` e poi `KILL` al gruppo; chiudere il pty manda `SIGHUP`], [`TerminateJobObject`, con il codice 1: tutto l'albero, subito; chiudere il Job Object, quando `reap` lo toglie o l'editor finisce, fa lo stesso],
)

ConPTY non passa i byte così come sono: li interpreta e ridisegna il suo
schermo verso l'editor, e gli spazi possono diventare movimenti del cursore.
I test di Windows guardano il testo senza sequenze e senza spazi.

Cinque decisioni:

+ *Su Windows il processo è un `Job`.* La libreria standard non avvia un
  processo con l'attributo della ConPTY, e un processo avviato con
  `CreateProcessW` non diventa un `Child`. `Process` ha una variante in più,
  solo su Windows, che `reap`, `stop_process`, `signal`, `kill` e `abandon`
  trattano accanto a `Local`; l'editor ricorda i suoi processi come
  `WeakProcess`, che può essere l'uno o l'altro. Costo: un ramo in più in
  ogni funzione di `process.rs`. Scartato: un tipo che imitasse `Child`
  dentro `Local`, che avrebbe cambiato tutti i suoi clienti.
+ *Il thread `pty end`.* ConPTY sopravvive al suo programma, e la sua pipe
  d'uscita finisce solo quando la si chiude; chiuderla aspetta che l'uscita
  sia letta. Un thread per programma ne aspetta la fine e chiude la ConPTY:
  l'uscita finisce come su Unix, e poi `reap` trova lo stato. Anche la
  chiusura di un `Pty` lasciato va su un thread suo, `pty close`, mai su
  uno che chi legge potrebbe aspettare. Costo: un thread fermo per ogni
  programma su Windows. Scartato: chiudere in `reap`, che si chiama solo
  dopo la fine dell'uscita.
+ *ConPTY a runtime.* Collegate, `CreatePseudoConsole` e le sue sorelle
  impedirebbero all'editor di partire sotto Windows 10 1809. Si cercano una
  volta con `GetProcAddress`. Costo: tre prototipi scritti a mano. Scartato:
  quelli di `windows-sys`, che le collegano.
+ *`ptsname` a turno.* `ptsname` risponde in una memoria sua, che la
  chiamata dopo sovrascrive, e `ptsname_r` non c'è su ogni Unix. Le chiamate
  dell'editor si alternano sotto un lock. Costo: due aperture insieme
  aspettano l'una l'altra, per un attimo. Scartato: `ptsname_r`.
+ *La misura ridetta.* La ConPTY di Windows 10 e di Server 2022 dimentica
  una `ResizePseudoConsole` che arriva mentre il programma si sta ancora
  collegando, come quella del primo frame dell'editor, che apre il pty a
  80×24 e lo misura sulla finestra subito dopo. La `Console` ricorda
  l'ultima misura chiesta, e il thread `pty end` la ridice dopo 0,25 s, 1 s
  e 3 s dall'avvio, se il programma è ancora lì; a una console che ha già
  quella misura non cambia niente. Costo: fino a tre chiamate in più per
  programma, e una misura chiesta nei primi istanti che arriva al più dopo
  3 s. Scartato: aspettare in `spawn` che il programma si colleghi, che da
  fuori non si vede; aprire il pty già della misura della finestra, che
  l'editor non sa ancora quando lo apre.

I test (`pty_tests`) girano nel workflow di rilascio anche sui runner
`macos-15` e `windows-2022`: la compilazione incrociata prova che il codice
compila, non che un pty si apre.

== Lo schermo del terminale <term-schermo>

Un programma in un terminale usa più di ciò che lo schermo dell'editor sapeva
dire: l'attenuato, il barrato, il lampeggio, l'invisibile, cinque
sottolineature con il loro colore, 256 colori per indice, la forma del
cursore. Lo schermo li ha per tutti i buffer, non solo per il terminale, e la
fotografia li porta a ogni front-end (@facce, @tui, @gui):

#ref-table(
  columns: (3.4cm, 1fr),
  header: ([Dove], [Che cosa]),
  [`Style`], [`dim`, `strike`, `blink`, `hidden`, che `set-face` nomina; `underline_style`, un `UnderlineStyle` --- singola, doppia, ondulata, a punti, a trattini --- e `underline_color`.],
  [`Color`], [`Rgb` o `Indexed`, uno dei 256 di xterm. `Theme::rgb` dà l'RGB di un indice: i sedici del tema, per default `XTERM_COLORS`, poi il cubo di 6 per 6 per 6 e 24 grigi.],
  [`Highlight::style`], [Uno stile scritto dentro, disegnato al posto di quello della faccia.],
  [`cursor_shape`], [La forma che una vista chiede per il cursore, un `CursorShape`: blocco, sottolineatura o barra; `None` lascia quella del front-end.],
  [`SCREEN_PROTOCOL`], [Dalla versione 5, con tutto questo sul filo (@remoto-protocollo).],
)

Cinque decisioni:

+ *Gli stili scritti dentro.* Un programma a 24 bit usa quante combinazioni
  di colori e attributi vuole, e farne facce farebbe crescere senza fine il
  registro, che cresce soltanto. Un'evidenziazione porta quindi uno stile
  suo, oltre alla faccia, e il tema non lo vede. Costo: un campo facoltativo
  in ogni evidenziazione, e uno stile intero sul filo per ogni tratto che lo
  porta. Scartato: una faccia per stile; un registro che dimentica, con id di
  faccia non più stabili.
+ *L'indice fino al terminale esterno.* Un colore per indice resta un indice
  fino al front-end, e la TUI lo passa com'è, come tmux: il programma ha i
  colori del tema di chi guarda. L'RGB serve solo dove la profondità non
  basta, e nella GUI, che non ha tavolozza: lì i sedici sono quelli del tema.
  Costo: un byte di genere per ogni colore sul filo. Scartato: risolvere
  l'indice nell'editor, che mostrerebbe i colori di xterm in un terminale che
  ne ha altri.
+ *Una forma del cursore facoltativa.* Senza richiesta il cursore resta
  quello del front-end: nella TUI quello che l'utente ha scelto per il suo
  terminale, nella GUI il riquadro o la barra secondo vim. Così il blocco che
  un programma chiede non si confonde con nessuna richiesta. Costo: la TUI
  rimette la forma dell'utente all'uscita. Scartato: il blocco per default,
  che cambierebbe il cursore a chi ne ha scelto un altro.
+ *Il lampeggio fermo nella GUI.* Far lampeggiare il testo vorrebbe
  ridisegnare la finestra due volte al secondo anche quando è ferma, che
  oggi non si aggiorna (@gui). La TUI lo chiede al terminale, che lo fa da sé.
  Costo: nella GUI un testo che lampeggia non si distingue. Scartato: un
  timer della finestra per il testo che lampeggia.
+ *I font di riserva del client.* In modalità server disegna il client, con i
  font della sua macchina: `--fallback-font` è un'opzione del client, e
  `--attach` la accetta. Dopo i file dati, dei font di sistema noti si prende
  il primo che c'è di ogni genere, perché un font CJK occupa decine di MB in
  memoria. Costo: un elenco di percorsi per sistema, che non trova un font
  installato altrove. Scartato: cercare tra tutti i font del sistema, che
  vorrebbe una dipendenza per leggerli e un avvio che cresce con loro.

== Il terminale nell'editor <term-editor>

`editor/terminals.rs` tiene i terminali per nome, accanto ai processi
dialoganti (@processi-dialoganti); le primitive stanno in
`primitives/terminals.rs`. `term-start NAME PROGRAM ARGS FUNCTION` apre un pty
di 80 per 24 (@term-pty), vi avvia il programma con `TERM` uguale a
`term-name`, `xterm-256color` per default, sopra l'ambiente di `setenv`, con
uno scrollback di `term-scrollback-lines` righe e la palette del tema o di
`term-palette` (@term-eventi), letti alla partenza, e fa il buffer NAME, con il ruolo `terminal` e
il modo `term-mode`. Il buffer porta il nome del suo terminale tra i suoi dati,
sotto `terminal`, e il testo del buffer non è una copia dello schermo: la
finestra disegna la griglia (@term-disegno). Il pty sta nella `Console`, che
gli dice la misura della finestra e lo chiude quando il programma è finito;
in una directory remota il pty è dell'agente di là, e la `Console` non ne ha
(@term-remoto).

#ref-table(
  columns: (3.4cm, 1fr),
  header: ([Dove], [Che cosa]),
  [`Console`], [Ciò che un terminale divide con i suoi thread: il `Terminal` sotto un `Mutex` suo, in un `Arc` che la fotografia legge, il `Process`, il pty, la coda dell'ingresso, lo stato, da quando un frame del programma è trattenuto, e due segnali atomici: eventi in attesa, uscita da consegnare.],
  [`Term`], [La voce della tabella: la `Console`, la FUNCTION, la directory di `with-directory` in cui è partito, il `WorkId` del thread che legge.],
  [Il thread del nome], [Legge l'uscita a pezzi di `BATCH`; per ogni pezzo, sotto il lock del terminale, fa il parsing nella griglia, ne prende le risposte e segna se ci sono eventi; poi aspetta il programma, lascia andare il pty e registra come è finito.],
  [Il thread `NOME input`], [Scrive al programma, in ordine, ciò che trova in coda: tasti, incolla e risposte, con `write_input`, lo stesso dei processi.],
  [`term-mode`], [Registrato all'avvio, con il ripiego di ogni tasto a `term-send-key` (@keymap).],
)

Gli eventi --- titolo, directory, collegamento, appunti, segni del prompt,
campanello, `eval`, le altre sequenze --- restano nella coda limitata del
`Terminal` (@term-eventi). `callbacks_owed` vede il segnale, e `tick` chiama
`run_terminal_events`, che prende gli eventi sotto il lock e li consegna come
le callback dovute (@callback-dovute): `(FUNCTION NAME KIND VALUE)`, ognuna
con un budget suo, senza lock, l'errore nel log, nella directory del
terminale. L'uscita viene per ultima, con lo stato come lo dà
`process-status`: si legge prima degli eventi, e quando c'è il thread che
legge ha già messo in coda tutti i suoi.

`term-send-key` legge un tasto come lo scrive `define-key`, ne fa un `Key` di
`term/input.rs` con i suoi modificatori e lo codifica con i modi del
programma, letti sotto il lock; `term-send-string` manda un incolla con
`input::paste`; `term-answer-clipboard` risponde alla domanda di OSC 52 con
`input::clipboard`, il testo in base64 chiuso da ST. Nessuna delle due aspetta: con la coda piena rispondono
`nil`, come `process-send`. `term-stop` ferma il programma come
`process-stop`, e il buffer resta.

Quattro decisioni:

+ *Il parsing nel thread che legge.* Il thread dei comandi non deve vedere i
  byte, né aspettare il parsing di un output lungo mentre l'utente scrive. Il
  thread che legge fa il parsing, un pezzo alla volta, sotto un lock che è
  solo del terminale. Costo: un lock in più, che chi legge la griglia prende
  e che un pezzo grande tiene per il tempo del suo parsing. Scartato: passare
  i byte al thread dei comandi, come l'output dei processi, che li farebbe
  aspettare il Lisp.
+ *Le risposte nella coda dell'ingresso.* Il programma aspetta la risposta
  prima di andare avanti, e la risposta non passa dal Lisp: il thread che
  legge la mette subito in coda per il thread che scrive, dietro i tasti già
  in coda, senza aspettare. Così un programma che non legge l'ingresso mentre
  scrive un output lungo non ferma chi lo legge. Costo: un thread per
  terminale, fermo quando non c'è nulla da scrivere. Scartato: scrivere dal
  thread che legge, che si fermerebbe su un ingresso pieno mentre il
  programma aspetta che si legga il suo output; scrivere i tasti dal thread
  dei comandi, che fermerebbe l'editor.
+ *Gli eventi nella coda del `Terminal`.* Una raffica di notizie, mille
  campanelli, non deve far crescere la memoria se il Lisp non tiene il passo.
  Restano nella coda limitata del `Terminal`, che perde le più vecchie, e il
  thread dei comandi le prende quando paga; un segnale atomico dice che ci
  sono, così che `callbacks_owed` non aspetti il lock. Costo: le notizie più
  vecchie di una raffica si perdono. Scartato: un `owe_callback` per evento
  dal thread che legge, in una lista senza limite.
+ *Il nome del terminale nel buffer.* Il titolo potrà rinominare il buffer, e
  il buffer deve restare del suo terminale: lo porta tra i suoi dati, e
  `term-send-key` senza NAME lo legge dal buffer corrente. Costo: una voce in
  più nei dati del buffer. Scartato: cercare il terminale per nome di buffer,
  che un cambio di nome romperebbe.

== Il disegno del terminale <term-disegno>

Una finestra il cui buffer porta il nome di un terminale (`TERMINAL`, in
`ui/terminal.rs`) non compone il testo del buffer: tolta la riga di stato,
`compute_tiled_views` chiama `terminal_view`, che compone le righe della
griglia e chiude la foglia (@composizione). Prima delle finestre `snapshot`
copia fuori dalla tabella dei terminali un `TerminalScreens`: per nome,
l'`Arc` del `Terminal` e una `Cell` per la misura. Viaggia in
`ComposeSettings`; la composizione legge il buffer --- il nome del terminale,
la riga di stato --- e lo lascia prima di prendere il lock del `Terminal`, una
foglia (@ordine-lock).

#ref-table(
  columns: (3.0cm, 1fr),
  header: ([Che cosa], [Come]),
  [Le righe], [L'ultima della finestra è l'ultima dello schermo, o tante righe più su quante ne dice `scroll_y`, che per una finestra di terminale conta le righe all'indietro dallo schermo vivo, entro lo scrollback. Ogni riga è tagliata alla larghezza della finestra: la coda di un carattere largo non ne dà un altro, un carattere largo tagliato dal bordo è uno spazio, i combinanti seguono il loro.],
  [Gli stili], [Un tratto di celle in uno stile diverso da quello predefinito è un `Highlight` nella faccia `default` con lo stile scritto dentro (`cell_style`, @term-schermo): un indice resta un indice, i colori predefiniti sono quelli del tema. Ogni stile si converte una volta per fotografia.],
  [Il cursore], [Nella sola finestra con il focus, se il programma lo mostra e la sua riga è tra quelle visibili, con la forma che il programma ha chiesto.],
  [La misura], [La finestra con il focus, se mostra il terminale, o la prima composta, scrive la sua misura nella `Cell`. Dopo i lock `follow_terminal_windows` fa la griglia di quella misura, con il reflow (dello scrollback soltanto su Windows), e la dice al pty, cioè al programma; se è cambiata chiede un'altra fotografia presto. In modalità server la finestra ha la misura dello schermo dell'ultimo client attivo, e il pty la segue.],
  [La rotella], [Sopra un terminale il cui programma ha chiesto il mouse, `handle_mouse_event` gli manda la rotella codificata come xterm (`wheel_to_terminal`); con Shift, o se non l'ha chiesto, `mouse-scroll` scorre lo scrollback (`scroll_terminal_window`).],
  [Il ridisegno], [Il thread che legge passa ogni pezzo a `terminal_output`. Se il programma non sta disegnando un frame suo (2026), `raise_soon` chiede una fotografia entro `TERMINAL_INTERVAL` (8 ms) dall'ultima. Durante l'output sincronizzato la `Console` segna da quando e non chiede nulla: chiede alla fine, o dopo `SYNC_LIMIT` (150 ms); quella scadenza la conta anche `next_redraw_in`, per un programma che tace a metà.],
  [`term-copy`], [Copia scrollback e schermo nel buffer `NAME copy`, di ruolo `view`: le righe tagliate dal margine di nuovo una, senza gli spazi in fondo --- ma non quelli prima del cursore --- né le righe vuote dopo il cursore; gli stili come overlay con lo stile scritto dentro (`OverlayTable::add_styled`, categoria `term-copy`); il punto dove era il cursore; dagli stili delle celle, dove cominciano i prompt e i collegamenti con il loro URI, tra i dati Lisp del buffer (`term-copy-prompts` e `term-copy-links`, per `buffer-get`). Una copia nuova riempie di nuovo lo stesso buffer (`adopt_text`).],
)

Cinque decisioni:

+ *La griglia letta nella fotografia.* Il testo del buffer non è lo schermo:
  tenerne una copia vorrebbe il thread dei comandi a ogni pezzo d'output, e
  una versione nuova del buffer ogni volta. La composizione legge sotto il
  lock del terminale le sole righe visibili. Costo: la fotografia tiene quel
  lock per il tempo delle righe di una finestra --- sotto i 5 ms per 200 per
  60 --- e il thread che legge intanto aspetta. Scartato: lo schermo copiato
  nel buffer.
+ *Gli stili scritti dentro anche negli overlay.* Il modo copia vuole gli
  stili delle celle come overlay, e una faccia per stile farebbe crescere il
  registro come per le evidenziazioni (@term-schermo). `Overlay` e
  `BufferHighlight` portano uno stile facoltativo, che `place` passa
  all'`Highlight`. Costo: un campo in più, quasi sempre `None`. Scartato:
  una faccia per stile.
+ *La misura dopo i lock.* Dire la misura al pty è una chiamata al sistema, e
  `ui/` non conosce il pty: la composizione scrive la misura voluta, e
  l'editor la applica quando ha lasciato i lock. Costo: la fotografia in cui
  la finestra cambia misura mostra ancora la griglia di prima, tagliata o con
  righe vuote; la seguente è giusta. Scartato: ridimensionare durante la
  composizione.
+ *Lo scorrimento contato dallo schermo vivo.* Zero è lo schermo vivo, che
  segue l'output, e una finestra che vi sta non deve fare nulla per restarci.
  Costo: mentre l'output scorre, ciò che si legge più su sale con lui; per
  leggere fermi c'è il modo copia. Scartato: contare dall'inizio dello
  scrollback, che si sposta quando lo scrollback perde le righe più vecchie.
+ *Il 2026 sospende la richiesta, non la fotografia.* Un frame a metà non
  chiede di essere disegnato; una fotografia chiesta da altro --- un tasto,
  un lavoro --- lo mostra com'è. Costo: di rado, per un fotogramma, un frame
  a metà. Scartato: tenere una copia dell'ultimo schermo finito, una copia
  per ogni pezzo d'output.

== Il terminale remoto <term-remoto>

In una directory `/ssh:` il pty lo apre l'agente di quella macchina, e se
quella macchina è Windows è la ConPTY; parser, griglia, eventi e disegno
restano nell'editor (@term-editor). `open`, in `primitives/terminals.rs`,
chiede a `connected_host` la macchina della directory corrente, come per un
processo (@remoto-processi): su un'altra, `spawn_remote_pty`
(`host/process.rs`) manda all'agente una `Pty` con il programma, gli
argomenti, la directory, le variabili --- `TERM` e quelle di
`:environment` --- e la misura, 80 per 24. L'agente apre un `Pty` di quella
misura (@term-pty), vi avvia il programma con l'ambiente di login sotto le
variabili, e risponde come a `Spawn`: il numero del processo, che è il
canale del suo ingresso; l'uscita, con gli errori, è il canale seguente
(@remoto-agente).

- *I canali al posto del pty.* Il thread del nome legge il `ChannelReader`
  invece dell'`Output` del pty, e il thread dell'ingresso scrive nel
  `ChannelWriter` invece dell'`Input`: sono gli stessi thread, con un `Read`
  e un `Write` qualunque, e la finestra di un canale ferma il programma
  quando la coda dell'editor è piena, come per un processo remoto.
- *La misura.* La `Console` non ha un pty: `resize` manda all'agente una
  `Resize` con `resize_remote`, e non ne aspetta la risposta. L'agente la fa
  sul thread che smista, con il pty che tiene nel processo finché non l'ha
  aspettato.
- *Il processo* è `Process::Remote`, come quello di `process-start`:
  `term-stop` manda `Stop`, `term-interrupt` scrive `^C` nel canale
  dell'ingresso, e la fine è l'`Exit`. Una connessione che cade finisce
  l'uscita senza un errore nel log, e lo stato è `lost`.
- *OSC 51* da un terminale remoto lo rifiuta il modulo `term`: il buffer
  ricorda il prefisso della macchina sotto `term--remote`, e `term--eval`
  non chiama nulla quando c'è.

`remote_term_tests` lo prova con `sh`, attraverso un agente servito nel
processo del test: l'output nella griglia, `stty size` prima e dopo un
`resize`, l'uscita con il suo codice.

Tre decisioni:

+ *Il pty di là, lo schermo di qua.* Un programma di un'altra macchina vuole
  un terminale di quella macchina --- `stty`, i segnali della disciplina di
  linea, `SIGWINCH` --- e lo schermo deve restare quello dell'editor, con le
  sue fotografie e il modo copia. L'agente apre il pty, e sulla connessione
  passano solo i byte del programma e i tasti, sui canali dei processi e con
  le loro finestre. Costo: ogni tasto, e ogni risposta a una domanda del
  programma, fa un giro della rete; un programma che all'avvio chiede la
  posizione del cursore aspetta quel giro. Scartato: `ssh -t` per ogni
  terminale, un secondo processo ssh con la sua password, fuori dalla
  connessione dell'agente; il parser nell'agente, che manderebbe la griglia
  invece dei byte e farebbe crescere l'agente.
+ *La misura come richiesta.* La misura deve arrivare al pty prima dei tasti
  battuti dopo, e chi la applica non deve aspettare la rete. `Resize` è una
  richiesta: va nella corsia di controllo, che passa prima dei dati dei
  canali, e l'agente la fa sul thread che smista, prima di dare al thread
  dell'ingresso i `Data` venuti dopo; nessuno ne aspetta la risposta.
  Costo: una misura che di là non si applica non si sa qui, e la griglia ha
  comunque quella nuova. Scartato: un tipo di cornice nuovo per i canali,
  per un uso solo; aspettare la risposta, che fermerebbe la fotografia per
  un giro della rete.
+ *`Pty` un'operazione a sé.* Un processo su un pty ha una misura, un canale
  solo per l'uscita e gli errori, e sempre una sessione sua. `Pty` ha gli
  argomenti di `Spawn`, senza i suoi due `bool` e con la misura, e
  `PROTOCOL` passa a 2. Costo: un agente vecchio, rimasto perché l'editor
  non ne ha uno per quel sistema, risponde con un `Fail` `Unsupported`, e il
  terminale non parte, dicendolo. Scartato: un campo in più in `Spawn`, che
  un agente vecchio leggerebbe come byte in avanzo, rifiutando anche i
  processi che oggi avvia.

== Le righe colorate <term-righe>

eshell, `compile` e `shell-command` mostrano l'output di un programma come
righe di testo in un buffer, non su una griglia. `term/lines.rs` legge gli
stessi byte del terminale con lo stesso parser (@term-parser) e ne fa testo e
stili. `Lines` tiene l'ultima riga, ogni carattere con il suo `CellStyle`, la
colonna, quanti di quei caratteri il buffer ha già (`shown`) e il primo
cambiato da allora (`changed`); `feed` restituisce un `Rendered`: quanti
caratteri togliere prima della fine dell'output, la parte dell'ultima riga
riscritta, il testo da mettere al loro posto, le corse di stile del testo,
contate in caratteri, e ciò che hanno detto le OSC 7.

- *Che cosa capisce.* SGR cambia la penna, con `rendition`, la stessa
  funzione della semantica (@term-semantica); `\r` torna a inizio riga, `\b`
  indietro di un carattere, e ciò che segue scrive sopra; `ESC [ K` cancella
  la riga dalla colonna, fino alla colonna o tutta; `\n` la chiude. Una OSC 7
  si legge e si toglie; ogni altra sequenza si toglie, e una tagliata da una
  lettura aspetta la seguente nel parser. Una OSC il cui `ESC \` ha perso il
  `\`, come in un prompt scritto male, finisce all'`ESC`, e ciò che segue
  resta testo, salvo una CSI o un'altra OSC: `mend` rimette il `\` prima del
  parser.
- *Nel buffer.* `render_lines` (`primitives/shell.rs`) toglie i caratteri
  riscritti e inserisce il testo con le due porte (@due-porte), e mette gli
  stili come overlay con lo stile scritto dentro (`add_styled`, categoria
  `line-reader`), come la copia del terminale (@term-editor). Il thread di
  `shell-command-start`, e quindi `compile`, lo fa alla fine del buffer con
  `render_as_writer`, sotto il lock del buffer come `append_as_writer`
  (@comandi-shell). eshell chiama `make-line-reader`, che restituisce una
  funzione con un `Lines` suo dentro, sotto un mutex: la chiama con il testo
  e la posizione del marcatore, e il punto resta su ciò su cui era.
- *Chi altro scrive.* Nel buffer di eshell scrive anche il modulo: la riga
  mandata, il valore di una riga Lisp, l'a capo dopo una password. Prima di
  leggere, la funzione confronta la colonna del marcatore con la riga che ha
  lasciato (`follow`): se è diversa, comincia una riga nuova, e non riscrive
  ciò che non ha scritto.

Tre decisioni:

+ *Lo stesso parser, un'altra semantica.* Le righe vogliono i colori e il
  `\r` di un terminale, ma non la sua griglia: un buffer di righe non ha una
  larghezza né un cursore che sale. `Lines` è un altro `Perform` sullo stesso
  `Parser`, e da `terminal.rs` prende solo `rendition`. Costo: ciò che sposta
  il cursore fuori dalla riga, come una barra che risale di tre righe per
  ridisegnarle, si toglie, e le righe ridisegnate si susseguono. Scartato: un
  `Terminal` per comando, la cui griglia ha una larghezza e perde ciò che
  esce dallo scrollback; il filtro in Lisp di prima, `eshell--escapes`, che
  toglieva anche i colori e serviva solo a eshell.
+ *L'ultima riga in memoria.* Un `\r` può arrivare in una lettura dopo la
  riga che riscrive, e una riga riscritta in parte tiene il resto con i suoi
  stili. `Lines` tiene l'ultima riga con gli stili e rende solo ciò che è
  cambiato da `changed`: il testo semplice si aggiunge senza togliere nulla,
  e riscrivere lo stesso testo non cambia il buffer. Costo: una riga senza
  `\n` resta tutta in memoria, un carattere e uno stile per cella. Scartato:
  rileggere la riga dal buffer a ogni lettura, che costerebbe la riga intera
  ogni volta e non saprebbe i suoi stili.
+ *Gli stili scritti negli overlay.* Uno stile RGB per corsa farebbe una
  faccia per stile, e il registro delle facce crescerebbe senza fine. Lo
  stile va nell'overlay, come nella copia del terminale; i colori per indice
  restano indici, che la tavolozza del tema disegna. Costo: un overlay per
  corsa, che il buffer tiene finché il testo resta: un `git log --color`
  lungo ne fa migliaia. Scartato: una faccia per ogni stile.

`term_lines_tests` prova la lettura da sola: le corse, il `\r` in una lettura
a parte, la riga riscritta in parte, `ESC [ K`, le sequenze tagliate, la OSC
senza `\` e `follow`; `eshell_tests`, `shell_tests` e `compile_tests` la
provano nei buffer, anche con `sh` vero.

== Le misure e i test <term-misure>

La sezione TERMINAL della suite delle prestazioni (`PERFORMANCE.md`,
`tests/perf/terminal.rs`) misura ciò che il terminale deve reggere. Gli
obiettivi valgono per una compilazione `--release` e, come tutti i tempi della
suite, non la fanno fallire. I valori misurati sono di un contenitore Linux
con 4 CPU Xeon a 2,1 GHz, nel dicembre 2026: la mediana di nove prove, e tra
parentesi la più lenta e la più svelta. Su quella macchina lo stesso binario
varia fino quasi al doppio da un lancio all'altro: per confrontare due
versioni del codice valgono le istruzioni contate da callgrind, non i tempi.

#ref-table(
  columns: (1fr, 3.4cm, 3.4cm),
  header: ([Misura], [Obiettivo], [Misurato]),
  [parser, semantica e griglia, su testo semplice], [almeno 100 MB/s], [167 MB/s (148--187)],
  [lo stesso, su testo con un SGR per carattere], [nessuno], [37 MB/s (28--45)],
  [l'eco di un tasto: dal byte del programma al frame, con l'attesa del ridisegno (@term-disegno)], [entro un frame, 16,7~ms], [8 ms, quasi tutti di attesa: il lavoro è 0,01 ms],
  [la fotografia di un terminale di 200×60, ogni cella con un colore], [sotto i 5 ms], [0,27 ms (0,24--0,38)],
)

Vi contano i tratti stampabili interi (@term-parser), le celle piccole e
senza allocazioni (@term-griglia), le righe danneggiate e il ridisegno
svelto (@term-disegno). I test:

- *I test d'oro scritti a mano*, uno per famiglia di sequenze
  (@term-semantica).
- *I test d'oro registrati.* `bash`, `vim`, `less`, `htop` e `tmux` sono i
  byte che quei programmi scrivono in un terminale di 80 per 24, raccolti con
  `script` da `scripts/record-term-golden.sh`, che dà a ciascuno i suoi tasti
  e taglia il flusso prima che il programma lasci lo schermo alternativo.
  Costo: una registrazione nuova dà byte diversi, `htop` soprattutto, e la
  griglia attesa si rifà con `TERM_GOLDEN_BLESS` e si rilegge prima di
  salvarla. Scartato: registrare a ogni test, che chiederebbe i programmi
  installati e darebbe griglie diverse da una macchina all'altra.
- *Il parser contro `vte`*, sugli stessi byte casuali da un seme fisso
  (@term-parser).
- *I pty su tre sistemi*, nei runner della CI (@term-pty).
- *A mano.* vttest ed esctest, dentro il terminale: chiedono di guardare lo
  schermo, e non entrano nei test.

== Ciò che resta aperto <term-aperto>

Ciò che non è ancora deciso.

- *eshell su un pty.* Darebbe a eshell i programmi che senza un terminale si
  comportano in un altro modo, ma riempirebbe il suo output di sequenze; oggi
  i comandi visuali si aprono in un terminale (@mod-eshell).
- *La ConPTY dentro l'eseguibile.* Quando mettere nell'eseguibile
  `conpty.dll` e `OpenConsole.exe` di Windows Terminal: quanto pesano, come si
  firmano, chi li aggiorna; e se prima basta una `conpty.dll` accanto
  all'eseguibile.
- *win32-input-mode* (`?9001`). ConPTY lo chiede, e porta i tasti come eventi
  di console, con i modificatori che i byte non dicono.
- *Option come Meta* su macOS, nella GUI: quale dei due tasti Option, e con
  quale impostazione.
- *Il modo 2027*, la larghezza per grafema: pochi programmi lo chiedono, e
  cambia il modo in cui la griglia conta le colonne.
- *Un terminale in due finestre* di misura diversa: quale misura ha il pty.
- *La grafica* (sixel, kitty): se e quando, dopo la fedeltà del testo.

// ===========================================================================
= I moduli Lisp <moduli-lisp>
// ===========================================================================

Quasi tutto il comportamento visibile è in `core/lisp/`: le associazioni dei
tasti, i comandi di alto livello, i modi dei linguaggi, l'interfaccia dei
completamenti. I moduli stanno in tre cartelle, per genere: `base/`, ciò con
cui gli altri sono scritti; `features/`, una funzionalità ciascuno;
`languages/`, un linguaggio ciascuno. I temi sono dati e non codice, e stanno
fuori, in `themes/`. `build.rs` mette ogni file di `core/lisp` nell'eseguibile
a ogni compilazione, e l'editor lo scrive in `lisp/<genere>` nella directory
dei dati (@dati-distribuiti): un modulo nuovo arriva da solo. `MODULE_KINDS`, in `editor/loader.rs`,
è l'elenco dei generi che `lisp-path` nomina; `loading_tests` controlla che
coincida con le cartelle e che ogni modulo distribuito sia caricato
dall'`init.lisp` predefinito, attraverso `default-configuration`.
`tests::shipped::default_modules` legge le righe `require` dell'init. Per
`default-configuration` legge le dichiarazioni `use-package` del suo sorgente
e aggiunge il nome del modulo in fondo all'elenco.

#ref-table(
  columns: (2.1cm, 3.4cm, 1fr),
  header: ([Genere], [Modulo], [Che cosa aggiunge]),
  [`base`], [`commands`], [`defcommand`, `save-match-data`, `with-eval-after-load` e altre macro di base.],
  [`base`], [`use-package`], [Dichiarazioni per caricare e configurare le feature (@mod-use-package).],
  [`base`], [`debug`], [`message`, `report-error`, il buffer `*Backtrace*`, `debug-on-error`.],
  [`base`], [`common-keymaps`], [Le associazioni di Emacs: movimento, kill, file, buffer, finestre, `C-g`.],
  [`base`], [`indent`], [Tab, `indent-region`, `newline-and-indent`, `electric-indent-mode`.],
  [`base`], [`minibuffer`], [`M-:`.],
  [`languages`], [`rust-mode`, `risp-mode`, `cc-mode`, `python-mode`, `toml-mode`, `bash-mode`, `cmake-mode`], [I modi dei linguaggi.],
  [`features`], [`dired`], [Una directory in un buffer (`C-x d`).],
  [`features`], [`completion`], [La striscia dei completamenti (`*completion-read-function*`).],
  [`features`], [`preview`], [Anteprima di `string-rectangle`.],
  [`features`], [`clipboard`], [Copia le uccisioni negli appunti di sistema.],
  [`features`], [`electric-pair`], [Chiusura automatica di parentesi e virgolette.],
  [`features`], [`buffer-list`], [`C-x b` e `C-x C-b`.],
  [`features`], [`tabs`], [`C-x t`, `C-<tab>`: i comandi delle tab (@mod-tabs).],
  [`features`], [`shell`], [`M-!`.],
  [`features`], [`manpage`], [Pagine di manuale.],
  [`features`], [`help`], [`C-h f`, `C-h k`, `C-h b`, `describe-prefix-keys`.],
  [`features`], [`which-key`], [I tasti che possono seguire una sequenza a metà (@mod-which-key).],
  [`features`], [`risp-repl`], [`M-x risp-repl`: `C-j` valuta il blocco prima del punto.],
  [`features`], [`occur`], [`M-s o`, `M-s g`.],
  [`features`], [`compile`], [`C-c c` e `M-g n`.],
  [`features`], [`project`], [`C-x p`: file, ricerca, compilazione e comandi alla radice di un progetto.],
  [`features`], [`theme`], [`C-c t`: scelta del tema.],
  [`features`], [`vim`], [L'editing modale.],
  [`features`], [`completion-at-point`], [Le cinque fonti di `C-M-i`.],
)

== Caricare una volta: `require` e `provide` <require>

Ogni modulo comincia con i `require` dei moduli che usa e finisce con il suo
`provide`. `require` carica il file solo se la feature non è già caricata;
`provide` la registra in `Loader`, il compartimento di ciò che è stato
caricato, con il file da cui viene: l'ultimo della pila di file che
`eval_source` tiene mentre valuta. Il modello è quello di Emacs: `features`,
`featurep`, `require` e `provide` hanno lì lo stesso nome e lo stesso senso,
`feature-file` è ciò che Emacs ricava da `load-history`.

`EditorState::require(nome, file, env)`, in `editor/loader.rs`:

+ Se `nome` è caricato, risponde `nome` e non fa nulla.
+ Cerca il file: `file`, se dato, come percorso o come nome nudo, o `nome`;
  un nome nudo è `nome.lisp` nella prima directory di `lisp-path` che lo ha.
  Se non c'è, una riga di log e `nil`.
+ `Loader::begin_require` lo segna come in corso; se lo era già, più fuori,
  è un ciclo, e l'errore nomina la catena (`ping -> pong -> ping`).
+ Legge il file, che deve essere Lisp valido, e lo valuta con `eval_source`.
  Un errore del lettore, un errore di valutazione o un file che non ha
  fornito `nome` sono un errore, che finisce nel log e risale.
+ `Loader::end_require` chiude il `require`: se è fallito, `nome` diventa
  `failed` e le feature #emph[fornite per la prima volta] dal suo inizio
  tornano a non esserlo, come in Emacs; i fallimenti registrati nel frattempo
  restano, per leggere il log.

`eval-after-load` consegna a `Loader` una funzione per una feature non ancora
fornita, o la chiama subito se lo è; `provide` le riprende e le chiama in
ordine, ognuna con il suo errore nel log, come un hook. `with-eval-after-load`
è una macro di `commands.lisp` sopra la primitiva.

#estratto("managers/loader.rs")[
```rust
let mut index = 0;
self.known.retain(|feature| {        // dopo un require fallito
    index += 1;
    index <= mark.known || feature.state != FeatureState::Loaded
});
```
]

Le dipendenze di un modulo sono ciò che usa, al caricamento o dopo. Tre sono
deboli e non si chiedono: `help` usa `manpage` se c'è, `manpage` usa
`help-key` se c'è, `vim` usa `manpage` per `:help` e `K`. Ognuno lo controlla
con `functionp` o `boundp`, e i due moduli si caricano in qualunque ordine.

== Dove si cerca <percorsi-moduli>

`set_search_paths`, in `editor/boot.rs`, dà il primo valore alle due liste,
ognuna nell'ordine in cui si cerca: prima la persona, poi i plugin, poi
l'editor.

#ref-table(
  columns: (2.6cm, 1fr),
  header: ([Variabile], [Directory, in ordine]),
  [`lisp-path`], [`<configurazione>/lisp`; la cartella di ogni plugin; `lisp/base`, `lisp/features`, `lisp/languages` nella directory dei dati (@dati-distribuiti).],
  [`theme-path`], [`<configurazione>/themes`; la cartella `themes` di ogni plugin; `themes` nella directory dei dati.],
)

Un file in una directory ne nasconde uno con lo stesso nome in una
successiva, e `find_module` lo scrive nel log. I moduli dell'editor si
cercano solo accanto all'eseguibile, non un livello sopra come i temi e le
pagine: un binario di test non ne ha accanto, e così ogni test comincia senza
moduli caricati, qualunque cosa chieda il suo `init.lisp`. `theme.lisp` legge
`theme-path` per `available-themes`, che elenca ogni nome una volta, in
ordine, e per `select-theme`, che prende il primo file trovato.

== I plugin <plugin>

Un plugin è una cartella di `plugins`, nella directory dei dati, con un
`plugin.lisp` che dice che cos'è:

```lisp
(define-plugin hello :version "0.1" :requires (dired)
  :manuals ("man/hello.txt")
  :description "Says hello from dired.")
```

All'avvio `find_plugins` legge il descrittore di ogni cartella con `Parser`,
come dati e senza valutarlo: il nome deve essere quello della cartella, e
una parola chiave sconosciuta si salta. Una cartella senza descrittore
valido si salta, con il perché nel log. I plugin trovati vanno in `Loader`,
che `plugins` e `plugin-info` leggono, e le loro cartelle in `lisp-path` e
`theme-path`; del loro codice non si carica nulla finché `init.lisp` non fa
`(require 'hello)`. `:requires` è un dato per chi installa: i moduli del
plugin chiedono da sé ciò che usano.
`:manuals` elenca i file del manuale con percorsi relativi alla cartella
del plugin. `plugin-info` espone l'elenco, che `manpage` usa anche per i
plugin di cui non è stato caricato il codice.

È la base di un gestore di pacchetti, che manca: nessun comando installa,
aggiorna o toglie un plugin, e versione e dipendenze non si controllano. Un
gestore aggiungerebbe una cartella e il suo descrittore; il caricamento
c'è già.

== Come è scritto un modulo <scrivere-moduli>

Un modulo è un file di `core/lisp/<genere>/`, con il nome della feature che
fornisce. Comincia con un'intestazione `;;;` di poche righe --- il nome e una
frase, che cosa aggiunge, la sua pagina del manuale utente (`User manual:`) e
la sua sezione di questo capitolo (`Design:`) ---, poi i `require` di ciò che
usa; finisce con una riga di log e il suo `provide`. `doc_pointer_tests`
controlla che ogni modulo distribuito abbia l'intestazione, e che il suo
rimando porti a un'etichetta che il manuale ha.

Dentro, le parti sono separate da intestazioni `;; ----` (lo stato, il disegno,
i comandi, i tasti e le facce), nell'ordine in cui chi legge le incontra; i
tasti e le facce stanno in fondo, accanto a ciò che legano. I nomi privati
hanno il prefisso del modulo e un doppio trattino, `dired--parent`; quelli
pubblici solo il prefisso. Un commento dice in una o due righe un perché che
il codice non dice; i perché più lunghi sono le decisioni qui sotto.

Quattro moduli --- `debug`, `minibuffer` e `common-keymaps` di `base/`,
`clipboard` di `features/` --- definiscono i loro comandi con `defun` e
`register-command` invece che con `defcommand`: si caricano anche senza
`commands.lisp`, come quando un test valuta il file da solo, e lì un
`defcommand` sarebbe la chiamata a una funzione che non c'è.

Molti moduli di `features/` hanno la stessa forma: un modo maggiore per un
buffer di servizio (`*dired*`, `*Buffer List*`, `*Themes*`), in sola lettura
tranne mentre lo si riscrive, i cui comandi rileggono dallo schermo ciò su cui
agiscono. Altri mostrano il loro buffer in una striscia in fondo al frame
(`display-buffer-at-bottom`, o `results-display` per le liste di posti), che
non prende il focus.

#ref-table(
  columns: (3.2cm, 1fr),
  header: ([Forma], [Moduli]),
  [buffer come stato], [`dired`, `buffer-list`, `theme`, `compile` (la prima riga è il comando)],
  [striscia in fondo], [`shell`, `compile`, `occur`, `completion`],
  [solo un hook], [`preview`, `electric-pair`, `completion` (il restringimento)],
  [Rust risponde, il modulo mostra], [`help`, `occur`, `completion-at-point`, `minibuffer`, `shell`],
)

== I moduli distribuiti <moduli-distribuiti>

Una sottosezione per modulo: che cosa fa, come, e le sue decisioni. Dove un
altro capitolo descrive già il meccanismo, la sottosezione vi rimanda.

=== `commands` <mod-commands>

Il registro dei comandi, la raccolta degli argomenti e `M-x` sono in Rust
(@comandi); il modulo aggiunge `defcommand`, `define-minor-mode` con
`minor-mode-wanted-p` e `define-globalized-minor-mode` (@modi-minori),
`string-prefix-p`, `string-suffix-p`, `save-match-data` e
`with-eval-after-load`; e `listed-buffer-names` con `listed-other-buffer`,
i buffer da offrire secondo `listed-buffers-functions` (@agganci-tab), qui
perché li usano moduli che non si chiedono l'un l'altro.

+ *Il necessario in Rust, lo zucchero qui.* Un comando che non sa raccogliere
  i suoi argomenti non è un comando, e un file di configurazione che non si
  carica non deve poterlo togliere. Senza questo modulo un comando si
  definisce lo stesso, con `defun` e `register-command`.
+ *`defcommand` passa il nome come stringa e le specifiche con `list`.* Il
  lettore trasforma una forma citata in dati mentre legge, e un unquote dentro
  una citazione (`',name`) è già un dato quando il backquote si espande.
+ *`save-match-data` senza gensym.* Il Lisp non ne ha: i dati salvati stanno
  sotto un nome che un corpo vedrebbe solo nominandolo.
+ *Nessun `()` in un'espansione.* La lista vuota che un backquote costruisce
  è `nil`, che `defun` e `lambda` non accettano come lista dei parametri: le
  funzioni senza argomenti che `define-globalized-minor-mode` e
  `with-eval-after-load` espandono prendono un `&rest` che non leggono.
+ *`save-excursion` tiene il punto in un marker, non in un numero.* Il corpo
  di solito modifica il testo: una posizione salvata come numero sbaglia di
  tanto quanto il corpo ha inserito o tolto prima del punto, il marker no.
  Il marker non avanza, come in Emacs: il testo inserito proprio sul punto
  gli resta dopo. Si toglie all'uscita, perché ogni marker si sposta a ogni
  modifica del suo buffer.
+ *Solo il punto torna, non il buffer corrente.* In Emacs `save-excursion`
  rimette anche il buffer corrente. Qui un buffer è corrente in modo
  duraturo solo quando è mostrato (`switch-to-buffer`; `with-current-buffer`
  si rimette a posto da sé), e rimettere il vecchio annullerebbe ciò che il
  corpo ha mostrato. Il punto torna nel buffer giusto con
  `with-current-buffer`, perché un marker si cerca nel buffer corrente.
+ *All'uscita il buffer si cerca prima di tornarci.* Un corpo che chiude il
  proprio buffer non ha sbagliato niente, e `with-current-buffer` su un nome
  che non c'è più farebbe un errore della sua uscita; quando invece il corpo
  fallisce, `unwind-protect` tiene il suo errore e scrive l'altro nel log.
  Un buffer rifatto con lo stesso nome non ha il marker: `marker-position`
  lì dice `nil` e non si tocca niente. Un buffer rinominato dal corpo non si
  ritrova, e il punto resta dove il corpo l'ha lasciato.  
+ *`listed-buffer-names` nella base.* `buffer-list`, `completion-at-point` e
  `menus` lo usano senza dipendere l'uno dall'altro. Scartato: metterlo in
  `buffer-list.lisp`, che legherebbe il completamento a un modulo che si può
  togliere.

=== `use-package` <mod-use-package>

La macro espande una dichiarazione in forme Risp. Le condizioni e le
impostazioni precedono il caricamento. `:after` registra una funzione che
attende le dipendenze, mentre `:config` usa `eval-after-load` quando il
caricamento è differito (@require). `:defer N` programma `require` con il
timer di inattività (@sfondo). La pagina `use-package` del manuale utente
descrive la sintassi e gli esempi.

Le funzioni provvisorie di `:autoload` e `:commands` chiedono la feature al
primo uso. Per `:mode`, l'espansione registra invece la feature insieme al
pattern e al nome del modo. Quando quel pattern vince, l'editor può caricare
il modo prima degli hook del buffer (@modi).

=== `debug` <mod-debug>

`message` scrive nell'area dei messaggi e nel log; `switch-to-messages`
mostra il log in `*Messages*`, come istantanea; `report-error` è ciò che
l'editor chiama quando un comando fallisce, dopo averlo scritto nel log
(@esecuzione): mette nell'area messaggi l'errore detto per chi legge, con
`set-echo-message`, perché nel log c'è già, e con `debug-on-error` apre
l'errore intero e la pila delle chiamate in una flottante `*Backtrace*`.

+ *L'errore di un comando passa da una funzione Lisp.* `report-error` si può
  ridefinire, e il modo di riferire un fallimento cambia senza toccare il Rust.
+ *Il buffer da cui si torna è ricordato.* `close-floating-window` rende il
  focus alla finestra, non il buffer corrente: il modulo ricorda il buffer
  della prima apertura, e una seconda flottante non lo sovrascrive.

=== `common-keymaps` <mod-common-keymaps>

I legami della keymap globale, sui tasti di Emacs, in una sezione per ogni
keymap che un tasto attraversa: i tasti da soli, poi quelli dopo un prefisso,
`C-x` e i prefissi sotto di lui (`C-x r`, `C-x n`, `C-x C-k`), `M-g`; poi i
tasti che ripetono un comando appena eseguito. I comandi del file stanno in
testa, prima dei tasti che li legano. Dentro una sezione i tasti vanno a
gruppi, e ogni gruppo comincia con un commento che nomina la pagina che lo
descrive. I tasti di un modo stanno nel suo modulo; Return sta in `indent`,
accanto al comando che esegue.

+ *`M-:` è qui, con il suo comando.* Valutare un'espressione è un tasto di
  base, che deve esserci anche senza il modulo `minibuffer`: il prompt che usa
  è quello del nucleo. `eval-expression-confirm` valuta al livello più alto,
  perché ciò che l'espressione definisce sopravviva al comando, e con l'errore
  catturato, perché un'espressione sbagliata si riferisca invece di chiudere
  il prompt.
+ *Una sezione per keymap, un gruppo per pagina.* Il file fa da indice dei
  tasti: chi cerca che cosa c'è dopo `C-x n` legge una sezione sola, chi cerca
  dove un tasto è spiegato trova la pagina in testa al gruppo, e `guide_tests`
  controlla le sezioni KEYS delle pagine contro questi legami. Nessun tasto è
  legato due volte, così l'ordine delle sezioni non cambia nulla.
+ *Due tasti dove i terminali ne mandano uno.* `C-/` e `C-_`, `C-M-i` e
  `M-<tab>` arrivano come lo stesso tasto su molti terminali: si legano
  entrambi.
+ *I numeri di riga senza tasto.* Costano colonne;
  `M-x display-line-numbers-mode` li accende, in un buffer
  (@mod-display-line-numbers).

=== `indent` <mod-indent>

Il modulo lascia a Rust `indent-width`, `indent-line`, `indent-for-tab-command`
e `newline-and-indent`; conserva le operazioni sulle regioni, la configurazione
e le regole dei linguaggi. Tab consulta `indent-function` e l'eventuale
`indent-levels-function`; Return indenta la riga che apre (`electric-indent-mode`)
e, da una riga vuota, conserva il livello scelto dall'utente. Il modulo ha la regola dei Lisp
(`lisp-indent-line`) e i lettori comuni delle regole dei linguaggi
(`prog-indent--code`, che maschera stringhe e commenti mantenendo le colonne).

+ *Una regola restituisce una colonna, non fa il lavoro.* Un modo può
  sbagliare solo un numero; `indent-region` può chiamarla cento volte senza
  cento occasioni di rovinare una riga; dove va il punto dopo è scritto una
  volta, in `indent-line-to`, non una per linguaggio.
+ *Il punto si rimette prima di toccare la riga.* Una regola legge il buffer
  muovendo il punto, e lo lascia dove ha finito. Rust lo ripristina anche
  quando la regola segnala un errore.
+ *Un rientro corretto è già una risposta.* Tab nel margine con alternative
  non inserisce spazi per il solo fatto che la riga non è cambiata. Senza
  alternative, `tab-always-indent` nil inserisce dopo il testo o ripetendo Tab;
  t indenta soltanto, complete prova anche il completamento. Return e le
  regioni non richiedono mai le alternative.
+ *Le regioni per numero di riga, e riselezionate.* Indentare una riga sposta
  gli offset di tutte quelle sotto; ogni modifica disattiva il mark, e la
  regione si riseleziona alla fine perché un secondo Tab agisca sullo stesso
  blocco. Una regione che finisce all'inizio di una riga non la copre.
+ *Uno stile sconosciuto vale `auto`.* Un refuso in `indent-region-style` dà
  il comportamento sensato, non un errore a ogni Tab.
+ *La regola dei Lisp legge la struttura.* `syntax-ppss` dice la profondità e
  dove si è aperta la lista: niente espressioni regolari né elenchi di parole,
  e vale per ogni modo che accoppia le parentesi. In una stringa la riga resta
  com'è; si allinea al delimitatore (elemento 4), non all'inizio
  dell'espressione, perché `'(a b)` si allinea alla parentesi.
+ *Le forme a corpo fisso sono proprietà dei simboli.* Come
  `lisp-indent-function` di Emacs: la forma di un linguaggio è dei suoi nomi,
  non di un modo che li legge.
+ *Return si lega qui.* Senza il modulo resta `insert-newline`, invece di un
  legame a un comando che non c'è.

=== `minibuffer` <mod-minibuffer>

Il prompt è in Rust (@minibuffer): `minibuffer-read`, i suoi tasti e la sua
storia, perché `M-x` funzioni qualunque modulo non si carichi. Il modulo
aggiunge solo un altro modo di mostrarlo: `floating-minibuffer-prompt`, una
finestra flottante al centro del frame, con le sue due impostazioni,
`minibuffer-width` (60) e `minibuffer-height` (3), dichiarate qui con `defvar`
perché solo questa funzione le legge. Nessun altro modulo lo chiede: tolto, si
perde il prompt flottante e nient'altro.

=== `auto-revert` <mod-auto-revert>

`auto-revert-mode`: un modo minore (@modi-minori) senza etichetta, che il
modulo accende in ogni buffer con il suo modo globale,
`global-auto-revert-mode`, acceso alla definizione. Il
controllo lo fa `FileWatcher` (@lavori-editor, @file-su-disco), che legge il
modo nel buffer in due punti: `watch_files_async_turn` salta un buffer che
non lo ha prima di avviare un thread per il suo file, e `file_check_for`
risponde che non c'è nulla da fare.

+ *Spento, il buffer non si guarda affatto.* Né ricaricato né segnato
  `stale`: chi spegne il modo in un buffer vuole che resti com'è mentre il
  file cambia, un log che un altro processo riscrive o un file su un mount
  che non risponde. La protezione non dipende dal watcher: il salvataggio
  confronta da sé il timbro del file con quello letto (`write_checked`), e
  si ferma se sono diversi.
+ *Nessun interruttore generale.* Il lavoro di sfondo gira sempre, e con
  nessun buffer da guardare non avvia thread e torna a dormire. Una
  variabile che lo fermasse sarebbe un secondo modo di dire la stessa cosa:
  per non guardare nessun file si toglie la regola con `minor-mode-disable`.
+ *Senza etichetta.* Acceso ovunque, come `show-paren-mode`
  (@mod-show-paren).

=== `buffer-list` <mod-buffer-list>

`C-x b` sceglie un buffer con il completamento (`fuzzy-filter`), `C-x C-b`
li elenca in `*Buffer List*`, uno per riga, con i tasti per passarvi e
ucciderli. Entrambi offrono `listed-buffer-names` (@agganci-tab); `C-u C-x b`
tutti i buffer.

`C-x <left>` e `C-x <right>`, `previous-buffer` e `next-buffer`, percorrono
la storia della finestra con il focus, `window-history` (@primitive-finestre).

+ *Il buffer è lo stato, come in dired.* Ogni comando rilegge il nome dalla
  riga, per colonna e non dividendo sugli spazi, che un nome può contenere. Un
  nome che non è più vivo dice che l'elenco è vecchio: lo si dice, non si
  agisce.
+ *Una passeggiata, non la storia com'è.* Mostrare un buffer mette in testa
  alla storia quello lasciato: andare indietro sulla storia così com'è
  rimbalzerebbe tra gli ultimi due. `buffer-list--walk` tiene l'ordine da cui
  la passeggiata è partita, la finestra, il punto in cui è e la storia come
  l'ha lasciata l'ultimo passo. Finché la finestra è com'era --- stesso
  buffer, stessa storia --- un altro passo prosegue; un buffer mostrato lì nel
  frattempo, o uno della storia chiuso, la fa ripartire. Così fanno in Emacs
  i buffer precedenti e successivi di una finestra, senza un secondo elenco
  per finestra nel nucleo. Scartato: chiedere se il comando precedente era
  lo stesso, che Lisp non sa, e che farebbe ripartire la passeggiata dopo
  un movimento del cursore.
+ *L'elenco non si uccide dall'interno.* Lascerebbe il cursore in un buffer
  che non c'è; `q` lo chiude. Dopo `close-buffer` si torna all'elenco prima di
  ridisegnarlo, perché la finestra può mostrare ormai un altro buffer.

=== `clipboard` <mod-clipboard>

Ogni uccisione e ogni copia va anche agli appunti di sistema: il front-end
la riceve dalla fotografia (@snapshot) e la consegna, con OSC 52 o con egui.
Il modulo è una variabile, `clipboard-sync`, e un comando che la inverte.

+ *Un imbuto solo.* `EditorState::kill`, da cui passano tutte le uccisioni e
  le copie, legge la variabile: poche righe coprono tutto. Non legata vale
  spenta, come nei test, che non caricano Lisp e non devono accodare sequenze
  per un terminale che non c'è.
+ *Gli appunti non si chiedono al terminale.* I terminali disattivano quella
  metà di OSC 52, che lascerebbe leggere gli appunti a chiunque scriva sul
  terminale, e la risposta arriverebbe mescolata ai tasti. Il testo entra con
  l'incolla, come `insert-pasted-text`.

=== `compile` <mod-compile>

`C-c c` esegue un comando e ne mostra l'uscita in una striscia; `M-g n` e
`M-g p` percorrono i posti che nomina, e ogni posto diventa una segnalazione
del produttore `compile` nel deposito (@segnalazioni). L'esecuzione è
`shell-command-start` (@comandi-shell); il modulo è il modo del buffer
d'uscita, la navigazione e il resoconto. Senza BUFFER, `compile` chiede
prima a `compile-run-functions` (@agganci-tab); l'esecuzione di prima è
`compilation--run`.

+ *Lo stato nel buffer.* La prima riga, `$ cargo build`, è il comando che `g`
  riesegue; nei dati del buffer stanno l'uscita chiesta e quanto ne è stato
  letto. Fuori dal buffer ci sono solo l'uscita della build più recente,
  `compilation--buffer`, e le segnalazioni di ogni uscita, che restano dopo
  che il buffer si chiude.
+ *I formati sono una lista.* I compilatori non concordano, e aggiungerne uno
  è una riga di `compilation-patterns`; vince il primo che corrisponde, e i più
  specifici vengono prima.
+ *La lista di tutti.* `next-error` percorre una lista di risultati (@risultati),
  la stessa di una ricerca. L'uscita di un compilatore arriva ancora mentre la
  si percorre: `compilation--rebuild` è il suo `results-refresh`, chiamato prima
  di ogni passo. Ricostruire è un'analisi per riga dell'uscita, qualche
  centinaio; analizzare ogni riga all'arrivo farebbe lo stesso lavoro più
  spesso e nel momento peggiore.
+ *`M-g n` sta in `common-keymaps`.* Percorre l'ultima lista fatta, da
  chiunque: legato qui, ogni produttore di liste dipenderebbe da questo modulo.
+ *I segni come sfondi.* Il testo sotto ha già i suoi colori.
+ *Due viste, una lettura.* La lista di `M-g n` e le segnalazioni leggono le
  righe con lo stesso `compilation--parse`, e nominano gli stessi posti; la
  lista non cambia per le segnalazioni. Restano due cose: la lista è l'uscita
  di quella build, nell'ordine in cui il compilatore l'ha scritta; le
  segnalazioni sono ciò che il deposito sa dei file, e lo schermo le disegna
  dove il testo è.
+ *La gravità dalla riga, o da quella prima.* gcc e clang scrivono `error:`
  sulla riga del posto, rustc sulla riga prima della `-->`; parla per un posto
  solo la riga subito sopra, e solo se non nomina un posto. Una gravità che
  valesse fino al posto successivo darebbe a una riga `file:riga:` qualunque
  quella di un messaggio lontano. Le forme sono `compilation-severity-patterns`,
  come i posti sono `compilation-patterns`.
+ *Un produttore per tutte le build, un resoconto per uscita.* Le
  segnalazioni stanno in `compilation--found`, una mappa dall'uscita chiesta
  --- BUFFER, o `*Shell Output*` --- alle segnalazioni per file; ciò che il
  produttore `compile` dice di un file è l'unione di ciò che ne dicono tutte
  le uscite (`compilation--publish`). Una build nuova dimentica solo ciò che
  aveva detto la build chiesta nella stessa uscita, e ridice i file che
  quella nominava: due build in due progetti, `*app-compile*` e
  `*lib-compile*`, parlano insieme. L'uscita chiesta, la chiave, sta nei dati
  del buffer d'uscita sotto `compilation--key`: una build chiesta in
  `*Shell Output*` mentre un'altra gira lì va in `*Shell Output*<2>`, ma
  prende il posto di quella, come prima; `g` in `*Shell Output*<2>` tiene la
  sua chiave. Scartato: una chiave per buffer d'uscita, che lascerebbe
  parlare insieme due `C-c c` della stessa build, con segnalazioni doppie.
+ *Il resoconto cresce con l'uscita, un lettore per uscita.* Quanto di
  un'uscita è stato letto, e la riga prima quando non nominava un posto,
  stanno nei dati del buffer d'uscita (`compilation--read`,
  `compilation--before`). Un lavoro `background-call` per chiave,
  `compile-findings CHIAVE`, tiene solo il tempo, un quarto di secondo per
  passo, e una build nuova nella stessa uscita prende il posto del suo, per
  il nome; il lavoro vero è nel suo ON-PROGRESS,
  tra un comando e l'altro (@sfondo), perché leggere il buffer d'uscita sposta
  il suo punto. Ogni resoconto legge le righe intere arrivate dall'ultimo,
  al più `compilation--report-lines`, e richiama `finding-set` solo per i file
  che nominano: rileggere tutta l'uscita a ogni passo costerebbe una build
  lunga al quadrato. Il lavoro si ferma quando l'uscita è stata letta tutta e
  il comando è finito, o quando il buffer non c'è più. Che sia finito lo dice
  `shell-command-end-functions`, su cui sta `compilation--ended`: annota lo
  stato nei dati del buffer (`compilation--ended`) e fa subito un passo, senza
  aspettare il quarto di secondo; quando tutto è letto, il passo ferma il
  lavoro ed esegue `compilation-finish-functions` con l'uscita e lo stato.
  Prima la fine si cercava nell'ultima riga a ogni passo: un modulo non
  poteva sapere quando una build era finita.
+ *Il file come chiave.* I file si nominano da `expand-file-name`, nella
  directory del buffer d'uscita: `a.c` e `./a.c` sono un file solo, e due
  insiemi per lo stesso file si sostituirebbero a vicenda.

=== `completion-at-point` <mod-completion-at-point>

Il comando `completion-at-point`, che chiede alle fonti e unisce ciò che
offrono, è in Rust (@completamento); il modulo è le cinque fonti --- percorsi,
parole del linguaggio, nomi dell'interprete, buffer, parole dei buffer --- e il
loro ordine. `capf-file-candidates`, i percorsi a cui completa un testo, è
il pezzo di `capf-file-name` che usano anche le fonti di altri moduli, come
quella di eshell (@completamento-eshell): una regola sola per elencare i file.
Le fonti dei buffer leggono `listed-buffer-names` (@agganci-tab).

+ *Una fonte di nomi prende i limiti da `bounds-of-thing-at-point`.* Così
  rivendica lo stesso testo delle altre, e i candidati si uniscono; solo
  `capf-file-name` rivendica un percorso intero.
+ *Nulla, non una lista vuota.* Una lista vuota fisserebbe la regione e
  chiuderebbe fuori le altre fonti.
+ *La parola che si scrive non si offre.* Sarebbe l'inizio comune di tutti i
  candidati, e senza la striscia il tasto sembrerebbe non fare nulla.
+ *La più specifica prima.* La prima fonte che risponde fissa la regione, e di
  un nome offerto due volte resta la prima descrizione; le fonti di un modo
  vengono prima di tutte.

=== `completion` <mod-completion>

Tab a un prompt e `C-M-i` in un buffer mostrano i candidati in una striscia
in fondo al frame, che si restringe scrivendo. L'editor chiama solo
`*completion-read-function*`, che il modulo imposta; senza il modulo Tab scorre
i candidati nel prompt.

+ *Il modulo non sa da dove vengono i candidati.* Riceve una lista e una
  funzione da chiamare con la scelta.
+ *La striscia non prende il focus.* Si continua a scrivere nel prompt o nel
  buffer, attraverso una keymap transitoria che lascia passare i tasti che non
  lega: `C-n` e `C-p`, non `n` e `p`, che si scrivono; Esc e `C-g` la chiudono,
  perché nient'altro toglie una keymap così.
+ *Il buffer è un'immagine.* I candidati stanno nel modulo, e la striscia ne
  mostra una pagina intorno alla selezione. Le celle hanno larghezza fissa,
  tagliate e non a capo, scritte anche oltre la fine: la posizione di un
  candidato si calcola, non si cerca. La selezione è la regione, che si vede
  anche in una finestra senza focus.
+ *Si restringe da tutta la lista.* Un backspace allarga di nuovo. In un buffer
  si filtra la lista iniziale; a un prompt si richiede, con
  `minibuffer-candidates`, perché un `/` scritto in un percorso vuol dire le
  voci di un'altra directory, e uno spazio dopo il nome di un comando un altro
  punto da completare (@minibuffer). Il testo si confronta
  con l'ultimo, perché il restringimento gira dopo ogni comando, anche dopo il
  `C-n` della striscia.
+ *Nessuna corrispondenza non chiude.* Un backspace riporta la lista. Un
  candidato solo si prende senza striscia: una finestra per una domanda con una
  risposta.
+ *Si chiude prima della risposta.* Chi la riceve può aprire un'altra striscia;
  ogni uscita chiude finestra, stato e keymap insieme.

=== `default-configuration` <mod-default-configuration>

L'`init.lisp` predefinito (`DEFAULT_INIT_LISP`, in `editor/boot.rs`) carica
questo modulo. Le sue dichiarazioni `use-package` sono eager e conservano
l'ordine di `default-configuration-modules`. Alla fine il modulo imposta
`dired-sort`, `mouse-mode` e `menu-bar-mode`.

+ *Un modulo e non un elenco nell'`init.lisp`.* L'`init.lisp` si scrive una
  volta sola e poi è dell'utente: un modulo aggiunto da una versione successiva
  non vi arrivava. L'elenco nel modulo arriva con l'editor, e l'`init.lisp`
  resta una riga e ciò che l'utente vi aggiunge.
+ *Togliere per nome, prima del `require`.* `default-configuration-skip` è un
  `defvar`, quindi un valore impostato prima che il modulo si carichi resta. Un
  modulo tolto che un altro chiede si carica lo stesso.
+ *Un elenco ricavato dalle dichiarazioni.* `default-configuration--load`
  ricava `default-configuration-modules` dai nomi delle feature e applica
  `default-configuration-skip` prima di ogni dichiarazione.
+ *Il bootstrap passa da `require`.* Finché la feature `use-package` manca,
  `default-configuration--load` usa `require` per i moduli. Lo stesso percorso
  funziona se l'utente salta `use-package` o se `lisp-path` è vuoto nei test.

=== `dired` <mod-dired>

Un file manager scritto come modulo: un modo, una keymap e pochi comandi, su
primitive che non sanno di file manager --- `list-dir`, `delete-file`,
`rename-file`. Cerca anche un file in tutto l'albero sotto la directory, con
l'indice dei file del nucleo (@indice-file).

+ *Il buffer è lo stato.* Nessuna variabile tiene la directory, nessuna
  tabella lega le righe ai nomi: la prima riga dice la directory, ogni riga
  porta un nome, e ogni comando rilegge lo schermo. Una directory ricordata a
  parte potrebbe non essere quella mostrata, e `D` cancellerebbe in una
  directory che l'utente non sta guardando.
+ *Un formato semplice.* L'intestazione, poi un nome per riga rientrato di due
  spazi: il rientro distingue una voce dall'intestazione. Colonne di dimensioni
  e date obbligherebbero ogni comando che legge un nome ad accordarsi con ogni
  comando che lo scrive.
+ *`..` si elenca.* Un elenco che non mostra la sua uscita sembra un vicolo
  cieco; `list-dir` lo omette, e il modulo lo rimette.
+ *Dopo ogni modifica si rilegge il disco.* L'elenco si ricostruisce da ciò che
  c'è, non si corregge per accordarsi a ciò che ci si aspettava.
+ *Un buffer di elenco.* Una directory aperta in un'altra finestra sarebbe un
  secondo elenco nello stesso buffer: si apre qui. `o` riusa la finestra in cui
  ha aperto l'ultimo file.
+ *Domande con risposta scritta.* Nulla nell'editor ridà un file cancellato.
  La risposta chiude sul percorso, in nessuna variabile, mentre l'utente fa
  altro; se la cancellazione è ricorsiva si decide insieme alla domanda.
+ *Un cliente dell'indice.* `dired-find-recursive` passa a `file-index` le
  directory di `find-file-recursive-ignore` come righe `nome/` e i file di
  `find-file-recursive-ignore-files` come file di esclusione: `.git` da solo
  esaurirebbe il limite, e filtrare in Lisp costerebbe una valutazione per file
  e per riga. Il prompt si apre subito, anche mentre la visita è fuori.
+ *Ogni Tab chiede di nuovo l'indice.* Il modulo non tiene una lista sua, ma
  la directory del prompt: i candidati sono quelli che l'indice ha in quel
  momento, e una visita ancora fuori ne aggiunge a ogni Tab.

=== `display-line-numbers` <mod-display-line-numbers>

`display-line-numbers-mode`: un modo minore (@modi-minori) senza etichetta,
spento finché qualcuno non lo accende. Il modulo lo fa con
`define-minor-mode`; il margine lo disegna la composizione di ogni finestra
affiancata che mostra un buffer con il modo acceso (@margine).

+ *Per buffer, non per finestra.* I modi minori sono dei buffer: due finestre
  sullo stesso buffer hanno tutte e due i numeri, o nessuna. Vim li dà alla
  finestra; `:set number` qui li accende nel buffer.
+ *Il tipo resta una variabile.* `display-line-numbers-type` è una preferenza
  di chi legge, la stessa in ogni buffer; il modo dice solo dove.
+ *Senza etichetta.* Il margine si vede.

=== `electric-pair` <mod-electric-pair>

Scrivere un delimitatore di apertura inserisce il suo compagno, scrivere quello
di chiusura lo scavalca, cancellare metà di una coppia vuota cancella
entrambi. Sta su `post-self-insert-hook`, nei modi che `electric-pair-enable`
nomina; la cancellazione è un comando sui tasti di `delete-backward-char` e
`delete-char`.

+ *Le coppie vengono dalla tabella sintattica.* La stessa di `forward-sexp` e
  dell'indentazione: nessuna seconda lista da tenere allineata.
+ *Un incolla non accoppia.* `post-self-insert-hook` non gira per un incolla,
  e il codice incollato ha già le sue parentesi.
+ *Lo stato prima del carattere scritto.* Al punto, descriverebbe la stringa o
  il commento che quel carattere ha appena aperto. In un commento nulla si
  accoppia.
+ *Le virgolette prima della regola delle stringhe.* Davanti a una virgoletta
  di chiusura si è dentro la stringa che chiude: la regola le rifiuterebbe
  tutte. Una virgoletta apre o chiude secondo ciò che le sta accanto.
+ *Prima di una parola non si accoppia.* Una `(` davanti a `foo` sta per
  avvolgerlo. Emacs lo rende configurabile; qui è la regola.
+ *Una lista già chiusa non si accoppia.* Una `{` cancellata e riscritta ha
  ancora la sua `}` più sotto: un'altra la raddoppierebbe. `balance-point`
  dice se la profondità torna a zero più avanti (@scanner).
+ *Una chiusura in più va alla fine del blocco.* Se il buffer è bilanciato
  senza di essa e c'è una lista da cui uscire; al livello più alto è un
  carattere voluto. Tolta e rimessa nello stesso comando, è un passo di undo.
+ *Rust non accoppia le virgolette.* Le lifetime lo renderebbero sbagliato più
  spesso che giusto.

=== `eshell` <mod-eshell>

`M-x eshell` fa girare una shell vera in un buffer, come lo `shell-mode` di
Emacs, e valuta come Lisp una riga che comincia con `eshell-lisp-prefix`, come
l'eshell di Emacs. Il modulo è tutto in Lisp, sopra cinque mattoni del nucleo:
`process-start` con `:errors merged` e `:environment`
(@processi-dialoganti), `process-signal` (@processi-figli), i marcatori
(@mark-overlay), `eval-string-top-level` (@valutazione) e `session-value`
(@memoria). Che cosa vede chi lo usa, e i limiti, lo dice la pagina `eshell`.

#canvas(height: 7.0cm)[
  #node(2.0cm, 1.0cm, 3.0cm, 1.1cm, [*shell* \ stdin; stdout + stderr \ in una pipe], fill: paper)
  #node(6.6cm, 0.6cm, 3.2cm, 0.7cm, [thread `NOME`], fill: accent.lighten(85%))
  #node(6.6cm, 1.9cm, 3.2cm, 0.7cm, [thread `NOME input`], fill: accent.lighten(85%))
  #node(6.6cm, 3.15cm, 3.2cm, 0.7cm, [`process-send`])
  #node(10.6cm, 0.6cm, 2.4cm, 0.7cm, [`Exchange`])
  #node(14.9cm, 0.6cm, 3.6cm, 0.9cm, [`eshell--receive` \ tra due comandi], fill: accent.lighten(85%))
  #node(14.9cm, 2.7cm, 4.2cm, 1.2cm, [`eshell--output`: eco e `\r\n` tolti; \ colori e `\r` (`make-line-reader`); \ la OSC 7 → la directory])
  #node(9.8cm, 4.7cm, 7.6cm, 0.9cm, [buffer: #h(0.3em) output … prompt #h(0.2em) *▸* #h(0.2em) riga scritta \ #text(size: 7pt)[▸ = il marcatore, che non avanza]])
  #node(2.6cm, 4.7cm, 3.4cm, 0.9cm, [`eshell-send-input` \ (`<ret>`)], fill: accent.lighten(85%))
  #node(2.6cm, 6.4cm, 4.2cm, 0.8cm, [`eval-string-top-level`])
  #carrow((3.5cm, 0.8cm), (5.0cm, 0.6cm))
  #carrow((8.2cm, 0.6cm), (9.4cm, 0.6cm), label: [`push`], dy: -0.25cm)
  #carrow((11.8cm, 0.6cm), (13.1cm, 0.6cm), label: [`tick`], dy: -0.25cm)
  #carrow((14.9cm, 1.05cm), (14.9cm, 1.95cm))
  #carrow((14.0cm, 3.4cm), (12.8cm, 4.25cm), label: [al marcatore], dx: 1.0cm, dy: 0.05cm)
  #carrow((6.0cm, 4.7cm), (4.3cm, 4.7cm))
  #carrow((2.6cm, 5.15cm), (2.6cm, 6.0cm), label: [`,`…], dx: 0.35cm)
  #carrow((3.4cm, 4.25cm), (5.0cm, 3.35cm), label: [altrimenti], dx: -0.9cm, dy: -0.1cm)
  #carrow((6.6cm, 2.8cm), (6.6cm, 2.25cm))
  #carrow((5.0cm, 1.9cm), (3.5cm, 1.3cm))
  #carrow((4.7cm, 6.4cm), (7.0cm, 5.15cm), label: [il valore, e il prompt di nuovo], dx: 2.6cm, dy: 0.25cm, dash: "dashed")
]

Lo stato di una shell sta nel suo buffer, con `buffer-put`: il nome del
processo (`eshell--process`), il nome della shell in `eshell-shells`
(`eshell--shell`), il marcatore (`eshell--marker`), l'eco attesa, il `\r`
finale dell'ultima lettura, la funzione di `make-line-reader`
(`eshell--reader`) e il punto della storia a cui è arrivato
`M-p`. La storia è una sola, una lista di stringhe dalla più recente, per
tutti i buffer.

- *I thread.* La shell gira e si legge sui thread di `process-start`: `NOME`
  legge la pipe unica a pezzi (`chunks`), perché un prompt non finisce una
  riga, e `NOME input` scrive ciò che `process-send` mette in coda. Il Lisp
  del modulo gira tutto sul thread dei comandi: `eshell--receive` è la
  funzione delle consegne, chiamata tra un comando e l'altro
  (@processi-dialoganti), e lavora nel buffer della shell con
  `with-current-buffer`. Il nome del processo è il nome del buffer, ed è la
  maniglia che `eshell-start` e `eshell-process` restituiscono al Lisp:
  `process-send`, `process-signal`, `stop-worker` e `work-list` la conoscono.
- *Il marcatore.* Divide ciò che la shell ha stampato da ciò che si sta
  scrivendo. L'output va al marcatore, che dopo l'inserimento si sposta alla
  sua fine; un marcatore che non avanza lascia davanti a sé ciò che si scrive
  proprio lì. Il punto, se era dopo il marcatore, si sposta con il testo
  inserito davanti: resta sulla riga che si sta scrivendo. Se era più su,
  resta dov'è.
- *L'invio.* `eshell-send-input` prende il testo dal marcatore alla fine,
  aggiunge il ritorno a capo, gli dà un overlay `eshell-input` e sposta il
  marcatore dopo di esso. Una riga con il prefisso va a
  `eval-string-top-level`, nel buffer della shell, e il valore si scrive al
  marcatore seguito dalla copia del prompt, il testo dall'inizio della riga al
  marcatore preso prima dell'invio: la shell non ha visto la riga, e non ne
  stampa un altro. Le altre vanno a `process-send`, con le righe unite dal
  `:newline` del profilo.
- *I filtri.* `eshell--output` unisce il `\r` finale della lettura
  precedente, che può essere la prima metà di un `\r\n`, fa di `\r\n` un
  `\n`, toglie in testa la copia della riga che una shell con `:echoes`
  stampa, e passa il resto a `eshell--render`: la funzione di
  `make-line-reader` del buffer (@term-righe) lo mette al marcatore con i
  colori come overlay, riscrive la riga dopo un `\r` --- una barra di
  avanzamento resta su una riga --- e toglie le altre sequenze, tenendo
  quella tagliata dalla lettura per la seguente. Una OSC 7,
  `file://HOST/PERCORSO`, diventa la directory del buffer. Una OSC il cui
  `ESC \` ha perso il `\` finisce all'`ESC`, e ciò che segue resta: un
  prompt rovinato da un terminatore sbagliato si vede ancora.
- *I comandi visuali.* Una riga il cui primo nome, senza la directory, è in
  `eshell-visual-commands` (vim, less, htop, top, ssh…) non va alla shell:
  `eshell--visual` la fa girare in un terminale (@term-editor), con
  `term--open` del modulo `term` e il programma del profilo --- `-c RIGA`,
  `/C` per cmd, `-Command` per PowerShell --- nella directory del buffer,
  anche su un'altra macchina (@term-remoto), e alla shell manda una riga
  vuota, perché dia di nuovo il prompt. Costo: il comando gira in una shell
  nuova, che non ha gli alias, le funzioni e le variabili non esportate della
  shell di eshell. Scartato: eshell su un pty, una domanda ancora aperta;
  riconoscere un programma che disegna dal suo output, quando ha già
  cominciato a scrivere.
- *Le password.* Dopo ogni consegna `eshell--output` guarda la riga su cui
  l'output finisce, dall'inizio della riga al marcatore: se
  `eshell-password-prompt-regexp` la riconosce, e a quella posizione non è
  stata già chiesta (`eshell--password-at`), la restituisce.
  `eshell--receive` la riceve fuori da `with-current-buffer`, perché il prompt
  si apra dal buffer in cui l'utente sta e lì gli ridia la tastiera, e chiama
  `process-send-password` (@password) con la riga come domanda: la password va
  dal segreto all'input della shell senza diventare una stringa Lisp, e non
  passa dal buffer né dalla storia. `:on-sent` va a capo nel buffer, come un
  terminale farebbe all'Invio, perché `sudo -S` e `getpass` non lo fanno. Se un
  altro prompt è aperto, un messaggio dice quale shell chiede, e
  `eshell-send-invisible` la manda quando si vuole.
- *La fine.* La consegna `exit` scrive `--- exited N ---` o `--- killed ---`
  e toglie il nome del processo dal buffer: da lì `eshell-process` risponde
  nil, e `M-x eshell` riavvia nello stesso buffer la shell che c'era. La
  chiusura del buffer ferma la shell da `after-close-hook`, con
  `closed-buffer-name`, che è il nome del processo.

*La shell remota.* In un buffer la cui directory è di un'altra macchina,
`eshell--launch` chiama `process-start` lì, e la shell gira sotto l'agente
(@remoto-processi); il marcatore, i filtri, le password e la storia non lo
sanno. Ciò che il modulo chiedeva alla macchina dell'editor lo chiede a quella
della directory corrente: la shell di login e il sistema (`host-getenv`,
`host-system-type`), i programmi del PATH (`host-executables`, una richiesta,
che anche in locale prende il posto del giro in Lisp sulle directory, 50 ms a
ogni Tab con 2 900 programmi), le variabili (`host-getenv-names`) e gli host
di ssh (`remote-hosts` con la directory del buffer). Il percorso della OSC 7
prende il prefisso della directory del buffer, `file-remote-p`: il nome
dell'host nell'URI è quello che la macchina dà a se stessa, che può non essere
l'alias. Dopo ogni riga mandata, `remote-forget-cache` dimentica ciò che la
connessione sapeva della directory, perché il comando può aver creato o tolto
file e il completamento deve vederli; costa una domanda all'agente per prompt,
la `file-directory-p` della OSC 7 che la cache non copre più. Scartato:
lasciare che la cache scada da sé, con il completamento indietro di
`remote-cache-ttl` secondi.

==== Far girare una shell senza un terminale <shell-senza-terminale>

Una shell interattiva si aspetta un terminale: un dispositivo che le dice
quanto è largo, che fa l'eco di ciò che si scrive, che trasforma `C-c` in un
segnale al gruppo in primo piano e che separa i lavori. Qui la shell ha solo
pipe, e ogni profilo di `eshell-shells` dice come farla funzionare lo stesso.
I profili sono dati, liste di proprietà, perché aggiungerne uno non chieda di
scrivere funzioni.

#ref-table(
  columns: (2.4cm, 1fr),
  header: ([Shell], [Come si avvia e perché]),
  [bash], [`bash --noediting -c "exec bash --noediting --rcfile /dev/fd/3 -i 4>&2 2>/dev/null 3<<'RC' …"`. `-i` la rende interattiva anche con lo stdin su una pipe: stampa il prompt, sullo stderr, che deve arrivare con l'output (`:errors merged`). Senza terminale, appena parte, dice «cannot set terminal process group» e «no job control in this shell»: ha ragione, ma qui non è una notizia, e bash parte con lo stderr su `/dev/null`, dopo averne salvato una copia sul descrittore 4. Il file di avvio, un here-document sul descrittore 3, rimette lo stderr, chiude il 3 e il 4 e legge `~/.bashrc`, come farebbe `bash -i`: gli errori del `.bashrc` e dei comandi si vedono. Gestisce `INT`: `process-signal` lo manda al gruppo, il comando in primo piano muore, la shell dà un nuovo prompt. Ignora `TERM`, e `process-stop` la chiude con il `KILL` dopo due secondi. `TERM=dumb`, `PAGER=cat` e `GIT_PAGER=cat` evitano i programmi che disegnano o impaginano; `PROMPT_COMMAND` stampa la OSC 7 prima di ogni prompt.],
  [sh], [`sh -i +o emacs`: la shell POSIX del sistema, che può essere dash (Debian, Ubuntu), bash (Fedora, Arch, macOS) o ash (Alpine). Come bash, ma il prompt è `PS1`, nell'ambiente, con la OSC 7 dentro e `${PWD}` espanso a ogni prompt. Ognuna legge i backslash del prompt a modo suo, dash ne toglie un livello e bash come sh due, ma nessuna rilegge il valore di una variabile: il terminatore `ESC \` sta in `RSEDIT_OSC_END`, e il prompt lo nomina. `+o emacs` spegne la modifica della riga, opzione che dash e bash conoscono (provate entrambe; ash solo se ha la modifica della riga): bash come sh, con `-i`, usa readline anche su una pipe, e readline ristampa ogni riga che legge; `--noediting`, che lo evita nel profilo di bash, dash lo rifiuta.],
  [cmd], [`cmd.exe /K "chcp 65001>nul"`: la pagina di codice della sua console nascosta (il processo parte con `CREATE_NO_WINDOW`) diventa UTF-8 prima del primo prompt; senza, i comandi interni scrivono nella pagina OEM, e ciò che non è ASCII arriva sbagliato. Con lo stdin su una pipe cmd stampa il prompt e poi ristampa ogni riga che legge: `:echoes` toglie la copia. `PROMPT=$E]7;file:///$P$E\$P$G` mette la OSC 7 nel prompt. Le righe finiscono con `\r\n`.],
  [PowerShell], [`powershell.exe -NoLogo -NoProfile -Command -`: legge i comandi dallo stdin, ma non stampa prompt, e senza prompt non si vede quando un comando è finito. Il profilo manda dopo ogni riga, con `:prompt`, un comando che lo stampa, e all'avvio, con `:init`, rende UTF-8 `[Console]::OutputEncoding`. `pwsh` è lo stesso per PowerShell 6 e seguenti, su ogni sistema.],
)

Le complicazioni, comuni o di una shell sola:

- *Niente terminale, niente isatty.* I programmi che lo controllano cambiano
  comportamento: niente colori, `ls` una voce per riga, nessun impaginatore;
  quelli che disegnano (vim, less, top) non funzionano, se
  `eshell-visual-commands` non li apre in un terminale; quelli che leggono una
  password da `/dev/tty` (sudo, ssh) non la trovano. Chi la legge dallo stdin
  (`sudo -S`, `read -s`, `getpass` di Python senza terminale) la riceve dal
  prompt delle password, come dice il punto *Le password*. Molti programmi tengono
  l'output in un buffer quando non scrivono su un terminale, e lo mandano a
  blocchi o alla fine.
- *Niente controllo dei lavori.* Senza terminale non c'è gruppo in primo
  piano: tutti i processi della shell restano nel gruppo che `process-start`
  le ha dato, ed è per questo che `INT` al gruppo raggiunge il comando in
  corso. `C-z`, `fg` e `bg` non hanno senso.
- *La fine dell'input è una sola.* La pipe dello stdin è della shell: chiuderla
  dà la fine dell'input al comando che la legge, ma anche alla shell, che
  finisce. Un terminale lo distingue (`C-d` alla riga vuota di `cat`), una
  pipe no.
- *Interrompere su Windows.* Non ci sono segnali: `C-c` è un evento della
  console, che `GenerateConsoleCtrlEvent` manda solo ai processi che
  condividono la console di chi lo chiama. La shell ha una console sua,
  nascosta; attaccarsi a quella (`AttachConsole`) staccherebbe l'editor della
  TUI dalla propria. `process-signal` risponde nil, e resta `process-stop`,
  che uccide la sola shell (@processi-figli).
- *L'eco.* Una shell che ristampa ciò che legge (cmd) produce la riga due
  volte. La copia si toglie solo se arriva in testa all'output dopo l'invio,
  come fa `comint-process-echoes` di Emacs; una riga scritta mentre un comando
  gira arriva dopo il suo output, e resta.
- *Le codifiche.* Il buffer è UTF-8, e il lettore sostituisce ciò che non lo
  è. cmd e Windows PowerShell scrivono nella pagina di codice della console,
  che `chcp 65001` e `[Console]::OutputEncoding` cambiano per l'output;
  Windows PowerShell legge lo stdin nella pagina che aveva all'avvio, e
  cambiarla da dentro non tocca il lettore già aperto.
- *Il prompt chiesto a PowerShell.* La riga di `:prompt` è un comando come gli
  altri: un comando che legge lo stdin (`Read-Host`) la legge, e un blocco su
  più righe, che `-Command -` chiude solo con una riga vuota, la prende come
  sua.
- *I ritorni a capo.* Le shell di Windows finiscono le righe con `\r\n`, e un
  programma che ridisegna una riga (una barra di avanzamento) usa un `\r` da
  solo: il primo diventa `\n` nel filtro, il secondo in `insert`, una riga per
  ogni stato della barra.
- *Gli escape.* Anche con `TERM=dumb` qualche programma colora, e il prompt di
  un `.bashrc` può avere colori: si tolgono, non si disegnano. Disegnarli
  vorrebbe dire tradurre SGR in overlay, il primo passo dell'emulazione di un
  terminale.
- *La directory.* La shell cambia directory da sé, e l'editor non lo sa. Il
  profilo le fa stampare la OSC 7 nel prompt, che il filtro legge: dove un
  `.bashrc` ridefinisce `PROMPT_COMMAND`, o il prompt è di chi scrive, la
  directory del buffer resta quella di partenza.
- *Le altre shell.* zsh senza terminale spegne ZLE, e stampa il prompt con le
  sue opzioni (`PROMPT_SP`, `PROMPT_CR`), che scrivono spazi e `\r` prima di
  ogni prompt; fish non è fatta per uno stdin che non sia un terminale. Non
  hanno un profilo; chi le usa ne scrive uno, con le opzioni che le
  addomesticano. Una REPL che legge righe, come `python3 -i -u`, va senza
  altro.

I test di `eshell_tests` fanno girare sh e bash, e il profilo di sh anche
con bash chiamato `sh`, come è `/bin/sh` dove non è dash; i profili di cmd e
di PowerShell non hanno un test, perché i test con processi veri girano solo
su Unix.

Le decisioni:

+ *Pipe, non pseudoterminale.* Un pty (`openpty` su Unix, ConPTY su Windows)
  darebbe l'eco, il controllo dei lavori, `C-c` e i programmi che disegnano,
  ma ciò che arriva sarebbe pieno di sequenze di movimento del cursore, che
  solo un emulatore di terminale sa leggere: è un'altra funzione, l'emulazione
  di un terminale, che userà un pty quando ci sarà. Con le pipe il buffer è
  testo, e il modulo è un comint.
+ *Una sessione propria.* Nel terminale vero `sh -i` e `bash -i` aprono
  `/dev/tty`, il terminale dell'editor, e il sistema li ferma perché non sono
  in primo piano: nessun prompt, nessun output. Emacs avvia i suoi processi
  con `setsid` per la stessa ragione; qui lo fa `process-start` per ogni
  processo dialogante (@processi-figli). Scartato: le opzioni delle shell
  che spengono il controllo dei lavori (`+m`), che bash legge dopo aver già
  provato a prendere il terminale.
+ *Lo stderr di bash spento finché non ha cercato il terminale.* bash dice
  di non avere il controllo dei lavori appena parte, prima di leggere i file
  di avvio: il file di avvio può solo rimettere lo stderr, dopo. Scartato:
  togliere quelle due righe dall'output, perché bash le traduce nella lingua
  di `LANG` e il testo cambia; `+m`, che arriva troppo tardi, come sopra.
+ *Una pipe sola per output ed errori.* Con due, due thread consegnano il
  prompt dello stderr e l'output dello stdout in un ordine qualunque, e il
  prompt finisce davanti all'output del comando che lo precede. Scartato: due
  pipe e un ordine ricostruito dopo, che non si può, perché due letture vicine
  non dicono quale scrittura è venuta prima.
+ *Il Lisp con un prefisso.* L'eshell di Emacs valuta una riga che comincia
  con `(`, ma lì la shell è sua. Qui la parentesi ha un significato in ogni
  shell supportata: una subshell in bash, un gruppo in cmd, un'espressione in
  PowerShell. Scartato: indovinare, valutando una riga che si legge come una
  forma il cui primo simbolo è una funzione, perché `(cd /tmp)` e `(ls)` sono
  comandi validi di bash e nomi plausibili dell'editor, e la stessa riga
  cambierebbe destinazione definendo una funzione. La virgola non significa
  nulla all'inizio di una riga di sh e bash, e il prefisso si cambia.
+ *Il prompt riscritto dopo il Lisp.* La riga valutata non arriva alla shell,
  che non stampa un prompt nuovo; il modulo riscrive quello di prima.
  Scartato: mandare alla shell una riga vuota, che chiederebbe il prompt alla
  shell, con il suo ritardo, e a cmd un'eco in più.
+ *Il marcatore nel nucleo, non un numero nel buffer.* Un numero tenuto dal
  Lisp andrebbe ricalcolato a ogni modifica sopra di esso: una riga cancellata
  nell'output, un undo. I marcatori li spostano già le tre porte; mancava il
  verso, e un'interfaccia Lisp.
+ *La storia nel modulo, non nel minibuffer.* Gli anelli del minibuffer
  (`managers/history.rs`) sono per prompt, tolgono solo la ripetizione della
  più recente, e la loro passeggiata è legata al prompt aperto. Quella della
  shell sceglie come trattare i doppioni (`eshell-history-duplicates`), si
  cancella dei doppioni a comando, e si conserva con `set-session-value`,
  letta la prima volta che serve, perché la sessione si legge dopo
  `init.lisp` (@memoria).
+ *La directory dalla OSC 7, non dai `cd`.* Emacs segue i `cd`, `pushd` e
  `popd` scritti (`shell-dirtrack-mode`), e sbaglia con un alias, uno script,
  `cd -` o un `cd` in una riga composta. La OSC 7 è ciò che la shell sa, nel
  formato che i terminali già leggono.
+ *Gli escape tolti, non disegnati.* Vedi le complicazioni: disegnarli è
  l'inizio di un terminale.
+ *La maniglia è il nome.* Il nucleo trova i processi per nome, e il nome del
  buffer è unico: un nome solo per buffer, processo e lavoro fa sì che
  `after-close-hook`, che riceve il nome del buffer chiuso, sappia quale
  processo fermare, e che `stop-worker` lo trovi.
+ *Il primo profilo è quello di `$SHELL`, o sh.* Su Unix sh c'è sempre; bash
  no (macOS ha zsh). Su Windows cmd, che è sempre lì e il cui comportamento su
  una pipe è il più semplice; PowerShell si sceglie con `eshell-shell`.

==== Il completamento <completamento-eshell>

Tab, in `eshell-mode`, è `completion-at-point`: lo stesso comando, lo stesso
filtro e la stessa striscia di ogni altro buffer (@completamento). Di eshell
c'è una fonte sola, `eshell-completion`, l'unica del modo, che fa ciò che in
Emacs fa pcomplete: legge la riga come la legge la shell, e chiede a chi lo sa
che cosa può andare nella parola al punto.

- *Una riga Lisp* si completa con le fonti di `completion-at-point.lisp`:
  `capf-file-name`, poi `capf-symbols`.
- *La lettura.* `eshell--words` legge dal marcatore al punto con la sintassi
  del profilo, `:syntax`, una voce di `eshell--syntaxes`: il carattere di
  escape, le virgolette, ciò che separa due comandi e le forme di una
  variabile. Un separatore (`;`, `|`, `&`, una parentesi) fa ricominciare il
  comando; `<` e `>` chiudono la parola senza farlo ricominciare, perché dopo
  viene un file. Ogni parola è `(INIZIO TESTO APERTA)`: dove comincia, il
  testo senza virgolette né escape, e la virgoletta rimasta aperta.
  `eshell--unwrapped` toglie davanti i comandi che ne eseguono un altro,
  `eshell-completion-wrappers`, con le loro opzioni.
- *La scelta.* Una parola che comincia come una variabile si completa con
  `getenv-names`; al posto del comando, con i programmi delle directory del
  `PATH` (su Windows quelli con un'estensione di `PATHEXT`) e i `:commands`
  del profilo, o con i file se la parola ha una `/`; dopo un comando, con la
  funzione che `eshell-completers` gli associa, o con i file
  (`eshell-complete-files`, sopra `capf-file-candidates`).
- *La scrittura.* Chi offre candidati li dà senza virgolette, e
  `eshell--quoted` li scrive come la parola è scritta: dopo la virgoletta
  aperta, o con un backslash davanti ai caratteri speciali di una shell posix.
  Se un nome ne ha lo dice prima una regexp sola, `eshell--special`: i
  programmi del `PATH` sono migliaia, e un giro carattere per carattere in Lisp
  costava secondi ed esauriva il carburante del comando.
- *La regione* va dall'inizio della parola alla fine della parola dopo il
  punto, e i candidati sono tutti quelli possibili: il filtro è di
  `completion-at-point`, come per ogni fonte.

Con 2 900 programmi nel `PATH` la fonte costa circa 50 ms in release e 300 in
debug; i file e le variabili, qualche millisecondo.

Le decisioni del completamento:

+ *Una fonte, non un secondo sistema.* Il filtro, la striscia, la scelta e la
  sostituzione sono quelli di `completion-at-point`; eshell aggiunge la
  lettura della riga e chi sa che cosa offrire, e per i file e i nomi del Lisp
  usa i pezzi di `completion-at-point.lisp`, `capf-file-candidates` e
  `capf-symbols`, invece di rifarli. Scartato: un comando suo su Tab, che
  chiami `completion-offer`, cioè un secondo ingresso, con `C-M-i` che nello
  stesso buffer darebbe altro.
+ *L'unica fonte del modo, con `:global nil`.* Le fonti globali dopo quella di
  eshell mescolerebbero le parole di tutti i buffer e i nomi del Lisp ai file
  e ai comandi, su una regione che spesso coincide. Le alternative:
  - una fonte che risponde sempre, per fissare la regione: le globali che
    reclamano lo stesso testo si aggiungono comunque, e una regione scelta
    perché non coincida è un trucco che si rompe alla prima fonte diversa;
  - l'elenco locale di Emacs, `completion-at-point-functions`, in cui un `t`
    dice dove vanno le globali e la sua assenza le esclude: è la stessa idea,
    ma qui rovescerebbe il significato degli elenchi che i modi hanno già,
    come quello di manpage, che contano sulle globali dopo le proprie;
  - una regola per tutti, «se una fonte del modo risponde, le globali non si
    chiedono»: toglierebbe le parole dei buffer a ogni modo che vuole
    aggiungere qualcosa e non sostituire.
  L'opzione è del modo e la decide chi lo scrive, come `set-local-keymap`
  decide dei tasti di un buffer.
+ *Le regole della shell sono dati.* Le sintassi (`eshell--syntaxes`), i
  comandi interni (`:commands`) e i completer (`eshell-completers`) sono
  tabelle: una shell o un comando nuovi non chiedono di toccare il lettore.
+ *Ciò che sa l'editor, non la shell.* Il `PATH` e l'ambiente sono quelli che
  l'editor dà alla shell; alias, funzioni e variabili definiti dopo restano
  fuori. Chiedere alla shell, come fa `bash-completion.el` con `compgen` in un
  processo a parte, darebbe di più, ma solo per bash, con un processo e
  un'attesa a ogni Tab: si può aggiungere come completer, e la fonte resta una.
+ *Niente cache dei programmi del `PATH`.* Costano 50 ms per Tab; una cache
  dovrebbe sapere quando una directory cambia, o un programma appena installato
  non comparirebbe.
+ *Niente opzioni, niente spazio dopo.* pcomplete completa le opzioni da una
  specifica per comando, o, da Emacs 29, dall'output di `--help`, e mette uno
  spazio dopo un completamento unico. Le opzioni si possono aggiungere in un
  completer; lo spazio chiederebbe al runner un candidato che non si confronta
  con ciò che è scritto.

=== `fill` <mod-fill>

`M-q` e `C-x f`, e `auto-fill-mode`: un modo minore (@modi-minori), con una
funzione del suo `post-self-insert-hook` che, dopo uno spazio scritto, chiama
`do-auto-fill` (@riempimento). Lo hook è del modo minore, e quindi gira solo
dove il modo è acceso; `minor-mode-enable` lo accende nei buffer nuovi di un
modo maggiore.

+ *Il primo modo minore.* È quello che i modi minori servivano a fare: acceso
  in un buffer e spento in un altro, con un'etichetta nella riga di stato e
  un hook che non deve controllare da sé se è acceso.
+ *Lo spazio, e non Invio.* Il gancio è `post-self-insert-hook`, che Invio non
  fa scattare: `newline` è di `indent`, e spezzare lì vorrebbe dire legare i
  due moduli. Una riga andata oltre la colonna si spezza al prossimo spazio.

=== `findings` <mod-findings>

`findings-mode`, senza etichetta e acceso in ogni buffer con
`global-findings-mode` come `show-paren-mode` (@mod-show-paren), fa disegnare
le segnalazioni del deposito (@segnalazioni-schermo); `M-g f` le elenca in
`*Findings*`, in `findings-list-mode`, e `M-x findings-list-under` elenca
quelle sotto una directory.

+ *Il modulo è solo la vista della lista.* Il disegno è in Rust; qui si
  chiedono le segnalazioni, si scrive una riga per ciascuna e le si attacca
  come lista di risultati (@risultati), che `next-error` percorre senza sapere
  da dove venga.
+ *Una riga nella forma di un compilatore.* `file:riga:colonna:`, con la
  colonna da 1, si legge come l'uscita di `compile` e si copia in un altro
  strumento; il file si nomina dalla directory della lista, perché la riga
  resti corta.
+ *La riga si conta, non si legge.* Come in `occur` (@mod-occur): un percorso
  con i due punti si legge in due modi, e la voce sa già dov'è.

=== `folding` <mod-folding>

I comandi che piegano un blocco e lo riaprono (`C-c @`), sul modello di
hideshow e outline di Emacs, e `za`, `zc`, `zo`, `zM`, `zR` del modulo `vim`.
Il meccanismo è in Rust (@fold); qui si sceglie che cosa piegare.

+ *Il modo dice come si trovano i suoi blocchi.* La proprietà `fold-method` del
  modo maggiore, letta con `get`, è `indentation` per Python, YAML e MATLAB, e
  un'espressione regolare per i titoli di Markdown; senza, le parentesi. La
  mette il file di ciascun linguaggio, non il modulo, perché la legge anche
  `narrow-to-defun` (@restrizione), che c'è anche senza folding. Un modo nuovo
  sceglie la sua con una riga, senza toccare il modulo.
+ *Il più interno, poi il più esterno.* `fold-close` chiude il fold aperto più
  interno intorno alla riga, o ne fa uno del blocco più interno; `fold-open`
  apre i fold chiusi che partono dalla riga e lascia com'erano quelli dentro.
  È ciò che serve per scendere di un livello alla volta in un file piegato
  tutto.
+ *Una categoria propria.* I fold dei comandi sono nella categoria `folding`:
  `fold-all` toglie i suoi prima di rifarli, e non quelli fatti da altri con
  `make-fold`, che chiude soltanto.
+ *I blocchi chiesti con una funzione da chiamare.* I comandi non chiamano
  `fold-blocks` direttamente: chiedono a `folding-blocks-functions`, un hook
  del buffer, passandogli la funzione che piega, e solo se nessuno se ne
  prende carico usano il `fold-method` del modo. Così una fonte che risponde
  più tardi --- un server LSP (@mod-lsp) --- e una che risponde subito
  stanno dietro la stessa domanda, e il modulo non sa nulla dei server. Il
  comando guarda la riga del punto quando i blocchi arrivano, non quando li
  ha chiesti.
+ *Tenuti nella sessione, rifatti se il file è lo stesso.* I fold della
  categoria `folding` di un file vanno nella sessione (@memoria) come valore
  per nome, `folding-files`, alla chiusura del buffer e prima di ogni
  scrittura, con la lunghezza del testo e la prima riga di ciascuno; aprendo
  il file, `find-file-hook` li rifà, dopo che il punto è tornato al suo posto,
  se la lunghezza è la stessa e per i soli fold la cui prima riga si legge
  ancora uguale. Un hash del testo direbbe di più, ma non c'è da Lisp, e un
  fold sbagliato nasconde righe che non dovrebbe: meglio non rifarlo. Per
  questo il modulo si carica all'avvio (`:demand t`) e non al primo tasto.

=== `hl-line` <mod-hl-line>

Fa `hl-line-mode` con `define-minor-mode`, etichetta `HL`, spento in partenza.
Il modulo contiene il comando e la sua docstring; l'effetto è in
`ui/compose.rs`, condiviso da finestre affiancate e flottanti
(@evidenziazioni). Usa la faccia incorporata `hl-line`, con il solo fondo:
non ha keymap né hook da aggiornare al movimento. Ogni tema distribuito dà
alla faccia un fondo suo, tra quello della pagina e quello della regione,
perché una selezione sulla riga del punto si veda; `monochrome`, che non ha
colori, usa il grassetto, e un test lo controlla per tutti i temi. Il punto e il layout del
fotogramma bastano per l'intera riga logica, comprese le continuazioni.

=== `help` <mod-help>

`C-h f`, `C-h v`, `C-h k`, `C-h b`, `C-h a` e `C-h ?`: le pagine dell'aiuto,
in `*Help*`, con una pila per tornare indietro. La pagina dei tasti raggruppa i
legami per la keymap da cui vengono, i modi minori compresi, e quella del modo
(`C-h M`) elenca i modi minori accesi con la prima riga del loro comando
(@modi-minori).

+ *Le risposte sono primitive.* `key-binding`, `where-is`, `function-doc` e le
  altre sono in Rust (@aiuto): nessun modulo può sbagliarle. Il modulo è le
  pagine.
+ *Due metà per comando.* Una chiede, ed è legata a un tasto; l'altra prende il
  nome, per il Lisp.
+ *Una pagina è una lista di righe.* Le funzioni che le costruiscono non
  toccano un buffer: si provano senza, e si sostituiscono senza toccare ciò di
  cui sono fatte.
+ *La pila tiene come ricostruire una pagina.* Una pagina ritrovata mostra
  l'editor com'è ora. Tornare indietro non spinge la pagina lasciata, o `l`
  scambierebbe le ultime due per sempre; la pila ha un limite,
  `help-history-length`.
+ *`describe-key` legge come l'editor.* Passa da `read-key-sequence`: ciò che
  dice è ciò che sarebbe successo.
+ *Documentata e non legata è uno stato.* Una variabile documentata prima che
  qualcosa la imposti non vale nil, e la pagina lo dice.

=== `which-key` <mod-which-key>

Fermati a metà di una sequenza, e l'area messaggi elenca i tasti che possono
seguire e che cosa esegue ciascuno, in colonne. Il modulo è la funzione che il
nucleo chiama, `which-key-hint` (@suggerimento-prefisso), e il comando che la
mette in `prefix-hint-function` o la toglie.

+ *Le risposte vengono da `keys-with-prefix`.* La stessa primitiva di
  `C-x C-h`: l'elenco e la pagina di `*Help*` dicono le stesse cose nello
  stesso ordine. Ogni tasto dopo il prefisso compare una volta, con il comando
  o `+prefix` quando altri tasti lo seguono.
+ *Ogni colonna è larga quanto il suo contenuto.* Il modulo cerca il numero di
  righe più piccolo con cui le colonne, riempite una alla volta, stanno una
  accanto all'altra. Una larghezza sola per tutte, quella del tasto e del nome
  più lunghi, lasciava una colonna sola a 80 caratteri per `C-x`.
+ *Ciò che non sta lo dice l'ultima riga.* Oltre le righe che il nucleo dà, la
  riga finale conta i tasti lasciati fuori e nomina `C-x C-h`, che li elenca
  tutti: il modulo sta sopra l'aiuto, non lo sostituisce.
+ *Acceso senza caricare nulla.* `default-configuration` mette
  `which-key-hint` in `prefix-hint-function` con un autoload: il modulo si
  carica alla prima sequenza che aspetta. Lo stato del modo è la variabile
  stessa, e spegnerlo lascia dov'è una funzione che non è la sua.

=== `lsp` <mod-lsp>

Un server di un linguaggio resta acceso accanto all'editor, legge i file di un
progetto e dice che cosa non va, con messaggi JSON-RPC preceduti da
un'intestazione `Content-Length` (LSP). Il modulo è tutto Lisp, sopra mattoni
del nucleo che non sanno nulla di LSP: i processi dialoganti nella forma
`messages` (@processi-dialoganti), il JSON dell'interprete
(`json-parse-string`, `json-serialize`), il deposito delle segnalazioni
(@segnalazioni) e il loro disegno (@segnalazioni-schermo), le righe e colonne
in altre unità e la misura di una stringa, `string-line-column`
(@posizioni-unita), `buffer-modified-tick` e l'osservazione delle modifiche,
`track-changes-begin` e `track-changes-end` (@due-porte), `completion-offer`
(@completamento), `replace-regions` (@modifiche-multiple), i modi minori
(@modi-minori), `project-root` (@mod-project), `find-file` e le liste di
risultati (@risultati). Ciascuno di questi mattoni ha un cliente che non è
LSP. Il nucleo non nomina il modulo, e un plugin può sostituirlo. Fa le
segnalazioni, la sincronizzazione, la definizione, le code action e il
completamento.

`lsp-mode`, acceso in un buffer che visita un file, cerca in `lsp-servers` la
voce del suo modo maggiore, `(MODE NOME (PROGRAMMA ARGOMENTI...) . PROPRIETÀ)`,
e la radice con `lsp-root-functions`, poi `project-root`. Un server è la coppia (nome della voce,
radice), e il suo nome è la stringa `lsp NOME RADICE`: è il nome del processo,
il produttore delle segnalazioni e la chiave delle proprietà in cui il modulo
tiene il suo stato (`put`, `get`).

#ref-table(
  columns: (3.0cm, 1fr),
  header: ([Proprietà], [Contenuto]),
  [`state`], [`starting`, `ready`, `stopping` o `dead`.],
  [`entry`, `root`], [la voce di `lsp-servers` e la radice.],
  [`unit`], [l'unità delle colonne che il server ha scelto, in quella di `position-to-line-column`: `char`, `utf-16`, `utf-8`.],
  [`capabilities`], [la mappa della risposta a `initialize`, così com'è.],
  [`requests`], [le richieste in corso: `(ID METODO CALLBACK BUFFER VERSIONE ORA)`, con BUFFER e VERSIONE quando la risposta vale solo per quel testo, e ORA quando ha una scadenza.],
  [`queue`], [i messaggi già scritti in JSON che `process-send` non ha ancora preso, nell'ordine.],
  [`documents`], [`(BUFFER URI FILE)` per ogni buffer del server, aperto presso di lui o in attesa che sia pronto.],
  [`raw`], [per file, l'ultimo elenco di `publishDiagnostics` così come è arrivato.],
  [`crashes`], [le ore delle cadute che contano ancora per `lsp-restart-limit`.],
  [`deadline`, `asked-stop`, `restart`], [l'arresto in corso: l'ora oltre la quale si ferma il processo, se l'arresto è stato chiesto, se dopo si riparte.],
)

Del documento il buffer tiene, con `buffer-put`, il server, l'URI, il
`languageId`, la versione --- 1 all'apertura, uno in più a ogni `didChange`
--- e il `buffer-modified-tick` dell'ultimo invio. Con un server che prende i
tratti, il buffer è anche osservato sotto la chiave `lsp` di
`track-changes-begin`, dall'ultimo invio. Con un'attesa, il buffer tiene anche
il `buffer-modified-tick` dell'ultima modifica vista e l'ora di `lsp--now` in
cui l'ha vista.

#figure(
  canvas(height: 8.4cm)[
    #lane(1.5cm, 0cm, 8.2cm, [buffer, comandi], w: 2.8cm)
    #lane(5.6cm, 0cm, 8.2cm, [modulo `lsp`])
    #lane(9.8cm, 0cm, 8.2cm, [processo], fill: accent.lighten(85%))
    #lane(14.2cm, 0cm, 8.2cm, [server], fill: accent.lighten(85%))

    #msg(1.5cm, 5.6cm, 1.2cm, [`lsp-mode` acceso: file, radice])
    #msg(5.6cm, 9.8cm, 1.7cm, [`process-start` … `'messages`])
    #msg(5.6cm, 14.2cm, 2.2cm, [`initialize`, `positionEncodings`])
    #msg(14.2cm, 5.6cm, 2.75cm, [risposta: capacità, unità], dash: "dashed")
    #msg(5.6cm, 14.2cm, 3.3cm, [`initialized`; `didOpen` di chi attende])
    #self-msg(1.5cm, 3.9cm, [un comando scrive])
    #msg(1.5cm, 5.6cm, 4.75cm, [`post-command-hook`])
    #msg(5.6cm, 14.2cm, 5.25cm, [`didChange`, versione + 1])
    #msg(14.2cm, 5.6cm, 5.8cm, [`publishDiagnostics`, tra due comandi], dash: "dashed")
    #self-msg(5.6cm, 6.15cm, [`finding-set`])
    #msg(5.6cm, 14.2cm, 7.2cm, [`shutdown`, poi `exit`])
    #msg(9.8cm, 5.6cm, 7.75cm, [consegna `exit`], dash: "dashed")
  ],
  caption: [
    La vita di un server, dall'avvio all'arresto. Ciò che arriva dal server
    arriva tra un comando e l'altro, come le callback del lavoro di sfondo; il
    modulo non aspetta mai una risposta dentro un comando.
  ],
)

*L'avvio.* Il primo documento di una coppia (voce, radice) fa partire il
server: `process-start` dentro `with-directory` sulla radice
(@directory-di-lavoro), senza shell, nella forma `messages`. `initialize` porta
`processId` null, `rootUri` e un solo `workspaceFolders`, la radice, le
`initializationOptions` della voce e le capacità del client. Finché la
risposta non arriva il server è `starting` e i documenti aspettano; alla
risposta il modulo legge l'unità e le capacità, manda `initialized`, poi
`didOpen` per ogni documento, e il server è `ready`. Una radice che risponde
`timeout` mette il buffer in `lsp--waiting`, e la domanda si rifà dopo il
comando seguente, quando la risalita ha la sua risposta ricordata.

*Le consegne.* Ogni consegna `output` è un corpo intero. Con `id` e senza
`method` è una risposta: si toglie dalle richieste in corso e va alla sua
callback solo se ciò su cui era stata chiesta c'è ancora --- il buffer vive, e
con la versione dell'invio ---; un `error` va nel registro, e nell'area
messaggi se la richiesta era per un buffer. Con `method` e `id` è una
richiesta del server, e ha sempre una risposta, perché un server che ne
aspetta una può fermarsi; con `method` e senza `id` una notifica, e quelle che
il modulo non conosce si ignorano. Ogni messaggio si scrive con
`json-serialize`: un campo assente si omette, un array vuoto è `[]`, un
booleano falso il simbolo `false`; nil non entra mai in un messaggio, perché
`json-serialize` lo rifiuterebbe. Gli id delle richieste sono interi piccoli,
esatti come float.

#ref-table(
  columns: (5.6cm, 1fr),
  header: ([Dal server], [Risposta]),
  [`workspace/configuration`], [per ogni voce, la sezione chiesta di `:settings`, scesa per i punti del nome, o null.],
  [`workspace/applyEdit`], [la modifica, con `lsp--apply-edit` (sotto): `applied`, e `failureReason` se rifiutata.],
  [`client/registerCapability`, `client/unregisterCapability`, `window/workDoneProgress/create`], [null.],
  [`window/showMessageRequest`], [il messaggio si mostra, senza le scelte; null.],
  [ogni altra richiesta], [l'errore `-32601`, metodo sconosciuto.],
  [`window/showMessage`, `window/logMessage`, `$/progress`], [notifiche: l'area messaggi e il registro; di un lavoro `$/progress` il registro ha l'inizio e i passi, l'area messaggi la fine.],
  [`textDocument/publishDiagnostics`], [un `finding-set` per quel file, sotto.],
)

*Lo svuotamento.* Un documento il cui `buffer-modified-tick` non è quello
dell'ultimo invio manda `didChange`, versione più uno, se il server vuole le
modifiche (`textDocumentSync` diverso da 0): un `contentChanges` solo, con il
tratto cambiato se il server prende i tratti (2), il testo intero altrimenti
(1). Si svuota sempre prima di ogni richiesta: ogni richiesta passa da
`lsp--request`, che svuota prima di scrivere, e un test controlla che nessun
altro punto del modulo scriva un messaggio con `id` e `method`. Gli altri
momenti li sceglie `lsp-send-delay`, attraverso `lsp--changes-noted`, che si
chiama dopo ogni comando (`post-command-hook` per ogni modo) e all'inizio di
ogni consegna del server. Con 0, il valore iniziale, svuota. Con un numero di
secondi, annota per ogni documento cambiato l'ora in cui l'ha visto cambiare
(`lsp--pending`) e accende l'orologio; a ogni passo `lsp--send-quiet` manda i
documenti fermi da almeno quel tempo, e l'orologio resta acceso finché un
server pronto ha modifiche in attesa. Con nil non manda niente: restano la
richiesta, il salvataggio, l'uscita del buffer dal server e le modifiche di
una code action o di un completamento, che svuotano da sé. Una
`publishDiagnostics` per un documento con modifiche in attesa si scarta,
perché le sue righe e colonne sono di un testo che non è più quello del
buffer. `didSave` segue
`after-save-hook`, dopo uno svuotamento, per i server che dichiarano `save`;
`didClose` segue lo spegnimento di `lsp-mode`, la chiusura del buffer
(`after-close-hook`, con il nome in `closed-buffer-name`), un
cambio di modo maggiore che ha tolto `lsp-mode` (controllato dopo ogni
comando), e `C-x C-w`, seguito da un `didOpen` del nome nuovo.

*I tratti.* `lsp--open`, con un server che prende i tratti, comincia a
osservare il buffer sotto la chiave `lsp` mentre ne legge il testo; ogni invio
legge ciò che è cambiato con `track-changes-end` e ricomincia subito a
osservare. Vim, nello stesso buffer, osserva una sessione di Insert sotto la
chiave nil e non ne è toccato. La risposta `(START REMOVED INSERTED
REMOVED-TEXT)` è in caratteri sul testo di adesso. L'inizio dell'intervallo è
lo stesso nel testo di prima e in quello di adesso, perché davanti a START
niente è cambiato: `lsp--position-at` lo traduce nell'unità del server. La
fine nel testo di prima non si può leggere nel buffer, dove quel testo non c'è
più: si ricava dall'inizio e dal testo tolto, REMOVED-TEXT, misurato con
`string-line-column` nell'unità del server --- la riga dell'inizio più le
righe nuove, e la colonna dell'inizio più quella della fine se non ce ne
sono. Il testo nuovo è INSERTED. Quando il testo tolto non si sa --- un undo
che è uscito dal tratto osservato, un file riletto da disco --- REMOVED-TEXT è
nil e il modulo manda il testo intero. `lsp--detach` smette di osservare.

*Le segnalazioni.* Una voce per diagnostica: `:start` e `:end` dalla `range`,
`:severity` da 1--4 in `error`, `warning`, `info`, `hint` (assente: `error`),
`:message`, `:code` se c'è, in stringa. La riga è quella LSP più uno, la
colonna quella del server, e `finding-set` riceve l'unità del server: le
converte il deposito, nel file aperto ora o più tardi (@segnalazioni). Un
elenco vuoto toglie le segnalazioni del file. L'elenco arrivato si tiene anche
com'è, in `raw`, per il contesto delle code action.

*La definizione.* `lsp--find` chiede al server del buffer, se la sua capacità
lo dichiara, un metodo che risponde posti --- `textDocument/definition` per
`lsp-find-definition`, `textDocument/references`, con `includeDeclaration`,
per `lsp-find-references` --- alla posizione del punto, con scadenza e solo
per il testo di adesso. La risposta --- una `Location`, un elenco di
`Location` o di `LocationLink`, o null --- diventa un elenco di
`(FILE . POSIZIONE)`, la `targetSelectionRange` di un `LocationLink` prima
della sua `targetRange`. Nessun posto è un messaggio. Uno solo: il buffer e il
punto da cui si era chiesto vanno in cima a `lsp--places`, `find-file` apre il
file e `lsp--position` porta il punto, nell'unità del server; `lsp-go-back`
toglie dalla cima e torna, se il buffer c'è ancora. Più d'uno: il buffer
`*lsp locations*`, in `lsp-locations-mode`, ha un'intestazione e una riga per
posto, e `results-put` gli dà una voce `("file" FILE RIGA COLONNA)` per riga,
che `M-g n` percorre. La colonna è in caratteri per un file che è un documento
del server, letta nel suo buffer; altrimenti è quella del server.

*Le code action.* `lsp-code-action` chiede `textDocument/codeAction` per la
regione attiva o per il punto, con scadenza e solo per il testo di adesso. Il
contesto è il vettore delle diagnostiche grezze che toccano l'intervallo:
`lsp--touching` scorre `findings-for-file`, che dà le segnalazioni nel testo di
adesso, conta il posto di ciascuna tra quelle del server e prende da `raw` la
diagnostica allo stesso posto. `lsp--actions` fa della risposta un elenco
`(TITOLO . AZIONE)`: le `isPreferred` prima, le `disabled` fuori, un titolo
ripetuto con `<2>`. `lsp--offer` apre `minibuffer-read`, con `fuzzy-filter`
sui titoli per i candidati; la risposta è il titolo esatto o il primo che
`fuzzy-filter` trova, e vuota è la prima azione. `lsp--take` manda un
`Command` a `workspace/executeCommand`, con i suoi argomenti come sono
arrivati; un'azione senza `edit` a un server con `resolveProvider` passa prima
da `codeAction/resolve`; poi `lsp--perform` applica la modifica e, se è
riuscita, esegue il comando dell'azione. Una richiesta `workspace/applyEdit`
del server passa dalla stessa `lsp--apply-edit` e ha per risposta `applied`,
con `failureReason` se rifiutata.

`lsp--apply-edit` svuota prima i documenti, così la versione di ciascuno è
quella del suo testo. Poi, tutto prima di cambiare qualcosa: da
`documentChanges` o da `changes`, un `(FILE VERSIONE MODIFICHE)` per file;
il buffer che visita il file, o `find-file` e il ritorno al buffer di prima;
il rifiuto se la versione c'è e non è quella del documento, se il buffer è di
sola lettura, se una voce crea, rinomina o cancella un file. Le `TextEdit` di
un buffer diventano `(INIZIO FINE TESTO)` con `lsp--position`, nell'unità del
server, ordinate per inizio senza scambiare quelle che cominciano nello stesso
punto, e due che si sovrappongono rifiutano tutto. Solo allora
`replace-regions` (@modifiche-multiple), buffer per buffer, le applica
dall'ultima alla prima tenendo il punto al suo posto: un passo di undo per
buffer. La primitiva cerca le sovrapposizioni anche da sé, ma in un buffer
solo; il modulo le cerca prima in tutti, perché un rifiuto non ne cambi
nessuno. I buffer restano da
salvare; `lsp--flush-all` manda subito il testo nuovo ai server.

*Il completamento.* `lsp-complete`, su `C-M-i` e `M-tab` nella keymap di
`lsp-mode`, chiede `textDocument/completion` alla posizione del punto, se il
server dichiara `completionProvider`, con scadenza, solo per il testo di
adesso, e al posto di una richiesta uguale ancora in corso. La risposta è un
elenco di voci o una `CompletionList`; arriva tra un comando e l'altro, e vale
solo se il buffer corrente e il punto sono ancora quelli. Il testo di ogni
voce è `textEdit.newText`, o `insertText`, o `label`, e di due voci con lo
stesso testo resta la prima. Il tratto che i candidati sostituiscono è la
`range` della prima voce che ne ha una, o il simbolo al punto
(`bounds-of-thing-at-point`). `completion-offer` offre i candidati su quel
tratto come `completion-at-point` offre quelli delle fonti; a scelta fatta
chiama una funzione del modulo con il candidato, che applica le sue
`additionalTextEdits` (un `use` in testa) con `replace-regions`. Quelle,
tradotte in offset quando la risposta è arrivata, si spostano della
differenza di misura del buffer se stanno dopo il tratto; una che lo tocca le
fa lasciare tutte, con un messaggio. Poi `lsp--flush-all`. Il completamento
automatico dopo un carattere di innesco (`triggerCharacters`) non c'è.

*L'arresto.* `lsp-shutdown` manda `shutdown`; alla risposta `exit`, e chiude
l'ingresso. Se dopo due secondi la consegna `exit` non è arrivata,
`process-stop`. Alla consegna `exit` il modulo toglie le segnalazioni del
server (`finding-clear` del produttore), dimentica richieste, coda e
segnalazioni grezze, e il server è `dead`; i documenti restano suoi, in
attesa. Una consegna `exit` non chiesta è una caduta: il server riparte da sé,
e i documenti si riaprono presso il nuovo come versione 1, al più
`lsp-restart-limit` volte in tre minuti; oltre, resta `dead` finché
`lsp-restart` non lo riavvia.

*Su un'altra macchina.* `lsp--start` dà al server il prefisso della sua
radice, `(file-remote-p root)` in `prefix`, nil su questa macchina; il nome
del server contiene la radice, e quindi il prefisso: due server della stessa
voce su due macchine non si confondono. `with-directory` sulla radice lo fa
partire là, e il programma si cerca nel `PATH` di login di quella macchina.
`lsp--uri` toglie il prefisso, perché il server vede i nomi del suo disco:
`/ssh:dev:/home/leo/a.rs` è `file:///home/leo/a.rs`. `lsp--file` lo rimette
ai nomi che arrivano: dal server, quando chi chiama lo ha --- `lsp--apply-edit`
lo passa a `lsp--workspace-files` e `lsp--text-edits`, perché un'azione scelta
nel minibuffer si applica a consegna finita ---, altrimenti da `lsp--prefix`,
che `lsp--deliver` lega mentre consegna con `setq` e `unwind-protect`, come
`project-with-root`: lo scope è lessicale, e un `let` non arriverebbe alle
funzioni chiamate. Una consegna `exit` con lo stato `lost` lascia il server
`dead` e `unused`, senza contare una caduta: il prossimo documento alla sua
radice lo fa ripartire, come dopo un arresto per inutilizzo, e `lsp-restart`
pure. `lsp--start` toglie `unused` a ogni avvio: rimasto dopo un
`lsp-restart`, farebbe chiedere al documento seguente il riavvio di un server
che va.

+ *Lo stato del protocollo nel modulo, non nel nucleo.* Le richieste in
  corso, le versioni, le segnalazioni grezze, le capacità sono di LSP; il
  nucleo ne avrebbe bisogno solo se un altro modulo le volesse uguali, e
  allora non sarebbero più di LSP. Il costo è una copia delle segnalazioni,
  nel deposito e nel modulo. Scartato: un campo opaco `:data` nel deposito,
  che darebbe al nucleo un dato che non sa leggere.
+ *Il nome del server come chiave di tutto.* Processo, produttore e proprietà
  hanno lo stesso nome, così `work-list`, `process-status` e
  `findings-of-producer` parlano dello stesso server, e lo stato si legge con
  `get` senza una tabella da tenere allineata. Le proprietà sono globali, e
  il nome contiene la radice: due server non si confondono.
+ *Un server per radice e configurazione, avviato dal primo buffer che lo
  chiede.* Un progetto con più crate ha un server, perché la radice è quella
  di `project`, con `.git` che vince; `c-mode` e `cpp-mode` con la stessa voce
  `clangd` ne hanno uno. Scartato: un server per tutto l'editor con più
  `workspaceFolders`, che non tutti i server reggono.
+ *Niente acceso da sé, ma caricato.* Le voci di `lsp-servers` ci sono,
  l'accensione è dell'utente con `minor-mode-enable`: un server mancante
  sarebbe un errore a ogni file aperto. `project-lsp-mode` la fa per i
  linguaggi il cui server è installato, che `lsp-server-available-p` dice
  con `executable-find` (@lsp-progetti). Il modulo è tra quelli di
  `default-configuration` perché, spento, costa un `post-command-hook` che
  senza server non fa niente.
+ *Si svuota prima di chiedere; a tempo solo se lo si sceglie.* Un'attesa
  dopo l'ultimo tasto risparmia messaggi ma lascia un intervallo in cui il server non ha il testo
  su cui gli si chiede; svuotare dopo ogni comando, all'inizio di ogni
  consegna e prima di ogni richiesta rende quell'intervallo vuoto: il server
  ha sempre ricevuto il testo su cui gli si chiede qualcosa, e il confronto
  delle versioni basta a scartare le risposte vecchie. Il costo è un
  `didChange` per comando che scrive. Chi preferisce meno messaggi sceglie
  un'attesa con `lsp-send-delay`, e paga con segnalazioni più tarde; la
  richiesta svuota comunque, perché è `lsp--request` a farlo e non chi
  chiede: una richiesta nuova non deve ricordarsene. L'attesa ricomincia a
  ogni modifica, come per gli altri client, così mentre si scrive non parte
  niente. Scartato: un invio al più ogni tanti secondi, che manda anche a
  metà di una parola.
+ *I tratti quando il server li prende, il testo intero quando il testo tolto
  non si sa.* Il testo intero costa la misura del file a ogni comando che
  scrive; il tratto costa ciò che il comando ha scritto. Un intervallo
  sbagliato è però un difetto silenzioso: il server lavora su un testo che
  non è quello del buffer. Per questo il tratto viene tutto dal nucleo ---
  l'inizio da `track-changes-end`, la fine dal testo tolto misurato da
  `string-line-column` --- e quando il testo tolto non si sa il modulo non lo
  ricostruisce, manda il testo intero, giusto per costruzione. Un osservatore
  sotto una chiave sua non tocca quello di vim. Scartato: copiare il buffer a
  ogni invio e confrontare le due copie, che costa la misura del file come il
  testo intero.
+ *Il completamento è un comando suo, non una fonte.* Le fonti di
  `completion-at-point` rispondono dentro il comando, il server dopo, tra un
  comando e l'altro: una fonte aspetterebbe fino alla scadenza. Il comando
  chiede, e `completion-offer` offre più tardi ciò che `completion-at-point`
  offre subito. Scartato: una fonte che risponde dall'ultima risposta
  ricordata, che offre al primo tasto i candidati della parola di prima.
+ *`utf-32` prima di `utf-16`, `utf-8` mai.* Il client offre in
  `general.positionEncodings` `utf-32`, che conta i caratteri come l'editor:
  nessuna conversione, e le colonne dei file non aperti sono giuste anche
  senza il loro testo. `utf-16` è l'obbligo del protocollo: le segnalazioni
  le converte il deposito, e resta da sbagliare solo dove il testo non c'è,
  dopo un carattere fuori dal piano di base. Scartato: offrire `utf-8`, che
  dove il testo non c'è sbaglia ogni colonna dopo una lettera accentata. Le
  posizioni lette nel testo di un buffer entrano da una funzione sola,
  `lsp--position`.
+ *Le segnalazioni di una versione vecchia si scartano.* Il deposito prende
  le posizioni del produttore come vere per il testo di adesso; una
  `publishDiagnostics` con una `version` diversa da quella del documento lo
  smentirebbe in silenzio. Il server, che ha la versione nuova, ne manda
  altre. Senza `version` si prende.
+ *Le capacità dichiarate sono quelle onorate.* Un server che crede il
  client capace di qualcosa glielo manda: il client dichiara le unità,
  `didSave`, `publishDiagnostics.versionSupport`, `workspace.configuration`,
  `workspaceFolders`, `window.workDoneProgress`, `definition.linkSupport`,
  `references`, `codeAction` con i letterali, `isPreferred`, `disabled`,
  `data` e la risoluzione di `edit`, `applyEdit` e
  `workspaceEdit.documentChanges`; niente registrazione dinamica né
  `resourceOperations`. Ogni funzione nuova aggiunge le sue.
+ *Un messaggio non si scavalca.* `process-send` non aspetta mai; ciò che non
  prende resta nella coda del server, che si svuota nell'ordine a ogni invio e
  a ogni consegna. Un `didChange` perso lascerebbe il server con un altro
  testo, e nessuno se ne accorgerebbe. Una coda oltre `lsp--queue-limit` vuol
  dire un server che non legge più: lo si ferma, come una caduta.
+ *Il tempo da un lavoro che dorme.* L'interprete non ha un orologio: un
  lavoro `background-call` che dorme un quarto di secondo per passo, come il
  resoconto di `compile` (@mod-compile), conta il tempo in `lsp--now` mentre
  qualcosa lo aspetta --- una richiesta con scadenza, un arresto, una caduta
  che conta ancora --- e si ferma quando niente lo aspetta. Le scadenze sono
  quindi almeno quelle dette. Scartato: una primitiva dell'ora, che il modulo
  non chiede per sé solo.
+ *`initialize` senza scadenza.* Un server che legge un progetto grande può
  metterci; togliere la richiesta lo lascerebbe `starting` per sempre, e un
  errore lo ferma comunque. `lsp-shutdown` e `lsp-restart` restano a chi
  vuole smettere di aspettare.
+ *La caduta ricomincia da capo.* Il server nuovo non sa niente: le
  segnalazioni del vecchio si tolgono, e i documenti si riaprono come versione
  1 con il testo di adesso.
+ *Una connessione caduta non è una caduta.* Una rete che va e viene dà al
  server remoto una consegna `exit` a ogni interruzione: contarle esaurirebbe
  `lsp-restart-limit` di un server che non ha nessun difetto, e ripartire
  subito troverebbe la macchina ancora da ricollegare. Lo stato `lost` lascia
  il server `dead` senza contare, con un messaggio; lo fa ripartire il
  prossimo documento del progetto, che per aprirsi ha già ritrovato la
  connessione, o `lsp-restart`. Il costo: finché nessuno apre un file del
  progetto o chiede il riavvio, i suoi buffer restano senza segnalazioni,
  anche a connessione tornata. Scartato: ripartire da sé con un'attesa che
  cresce, che terrebbe acceso l'orologio e tenterebbe connessioni che
  nessuno ha chiesto.
+ *Chiudere l'ultimo buffer non ferma il server.* Riaprire un file del
  progetto costerebbe di nuovo l'indicizzazione. All'uscita dell'editor non
  c'è un hook: i processi ancora vivi si fermano con il loro gruppo
  (@processi-figli), e il server riceve `TERM` senza `shutdown`, come quando
  un editor cade.
+ *Il registro in un modo suo.* `*lsp NOME RADICE*` ha lo stderr e i messaggi
  del server, troncato dall'inizio oltre `lsp-log-limit`. Il nome porta la
  radice perché due server della stessa voce non si mescolino; il modo
  maggiore `lsp--log-mode` evita che `lsp-mode`, chiesto per
  `fundamental-mode`, si accenda nel registro e lo rifiuti a ogni riga.
+ *Gli URI in Lisp.* All'uscita si scrivono in `%XX` solo i caratteri ASCII che
  un URI non tiene, gli altri restano come sono, e i server li accettano.
  All'entrata si leggono anche le sequenze UTF-8 in `%XX`: l'interprete non ha
  una funzione dal codice al carattere, e il modulo le fa diventare escape
  `\u` che `json-parse-string` legge.
+ *Le posizioni che escono da una funzione sola.* Come quelle che entrano
  passano da `lsp--position`, quelle che il client manda --- il punto di una
  definizione, e poi di un completamento o di una code action --- passano da
  `lsp--position-at`, che usa `position-to-line-column` nell'unità del
  server e toglie uno alla riga. Altrove non si converte.
+ *La pila dei posti nel modulo.* L'editor non ha un anello dei mark, e solo
  `lsp` salta per ora: la pila è sua, `lsp--places`, con buffer e punto, che
  le modifiche successive possono spostare. Quando un secondo modulo vorrà
  tornare da un salto --- una ricerca dei tag, un `grep` --- la pila diventerà
  un modulo Lisp suo. Scartato: un anello dei mark nel nucleo, per un solo
  utente.
+ *Un posto solo si raggiunge, più d'uno si elenca.* È ciò che fanno gli
  editor che parlano LSP, e `references` dà quasi sempre una lista; la lista
  è quella di `results-put`, così `M-g n` la percorre come un `grep` e il
  modulo non ha un suo modo di camminare. Le domande che rispondono
  posti --- `definition`, `declaration`, `typeDefinition`, `implementation`,
  `references` --- passano da `lsp--find`: le altre si aggiungono con un
  comando di una riga e la loro capacità.
+ *Il contesto dal posto nell'elenco.* Le diagnostiche grezze hanno le
  posizioni del testo di quando sono arrivate; dopo una modifica non dicono
  più che cosa tocca il punto. Le segnalazioni del deposito sì, perché le
  seguono i marcatori, e il deposito le tiene nell'ordine in cui il server le
  ha mandate: il posto di una tra quelle del server è il posto della sua
  diagnostica in `raw`. Scartato: confrontare l'intervallo con le posizioni
  grezze, giusto solo finché nessuno scrive.
+ *Una modifica tutta o niente.* Un `WorkspaceEdit` fatto a metà lascia i file
  in uno stato che nessuno ha calcolato, e il server crede l'opposto di ciò
  che è. Ogni controllo --- i file, le versioni, la sola lettura, le
  sovrapposizioni --- precede la prima modifica, e gli offset si calcolano
  tutti sul testo di prima. Scartato: applicare i file che si possono e dire
  gli altri.
+ *Le sostituzioni nel nucleo.* Applicarle dall'ultima alla prima tenendo il
  punto al suo posto è ciò che i commenti fanno in Rust, ed è il pezzo più
  delicato: `replace-regions` lo fa con lo stesso `apply`, e parla di
  intervalli e testo, non di server. Il modulo tiene la traduzione delle
  `TextEdit` e il controllo delle sovrapposizioni in tutti i buffer prima del
  primo. Scartato: il giro in Lisp, con `delete-region`, `insert` e il punto
  ricalcolato a mano, una seconda copia della stessa aritmetica.
+ *Una risposta vuota prende la prima.* Le azioni arrivano con la preferita
  in testa; `C-c a` e `<ret>` la prendono senza scriverne il titolo, come
  `M-.` va a una definizione sola.
+ *`lsp-mode` dice perché si spegne.* In un buffer senza file, o in un modo
  senza voce, il modo si spegne da sé dal suo `minor-mode-hook`; il messaggio
  del comando, che arriva dopo, coprirebbe il motivo, che il corpo del comando
  ridice.
+ *I `foldingRange` dietro i comandi di `folding`.* Il modulo si mette su
  `folding-blocks-functions` per `lsp-mode`, quando `folding` è caricato: con
  un server pronto che li dà, chiede `textDocument/foldingRange` e passa ai
  comandi i blocchi dalla fine della prima riga alla fine dell'ultima di ogni
  intervallo, come li dà `fold-blocks` (@mod-folding). Il client dichiara
  `lineFoldingOnly`, perché un fold nasconde righe intere e il server lasci
  fuori la riga della parentesi di chiusura. La risposta vale solo per il
  testo per cui è stata chiesta (`:buffer`): arrivata dopo una modifica, si
  scarta, e il comando non fa niente.

=== `manpage` <mod-manpage>

`C-h m` completa sulle pagine dell'editor e su quelle dichiarate dai plugin.
`manpage-system-prompt` completa sulle pagine di sistema. `K` apre la pagina
nominata dalla parola sotto il cursore, cercando prima nei manuali dell'editor
e dei plugin. `man` formatta le pagine del sistema, con `manpage-path` come
`MANPATH`.
Il nome arriva alla shell tra apici, con `shell-quote-argument`, e
`printf(3)` diventa la sezione e il nome, `3 printf`, come in Emacs: un nome
con spazi, `;` o `*` arriva a `man` e non alla shell. Una pagina dell'editor
si cerca solo per un nome di lettere, cifre, `.`, `_`, `+` e `-`, senza `..`,
che non può uscire dalla directory delle pagine.

+ *La variabile decide ciò che si trova.* `manpage-path` è il `MANPATH` di
  `man`, non solo l'elenco del completamento.
+ *Prima `man -w`.* `man` da solo, su alcuni sistemi, scrive «No manual entry»
  sull'uscita, che sembra una pagina; e un sistema senza manuali può avere un
  `man` che si scusa ed esce con 0: conta la forma della risposta, non il
  codice d'uscita. `-P cat` evita un pager che aspetterebbe un tasto.
+ *L'enfasi diventa overlay.* Il grassetto e il sottolineato che `man` segna
  sovrascrivendo diventano overlay; le intestazioni si colorano dal layout.
+ *L'elenco dei nomi si tiene, e si costruisce in background.* Una fonte di
  completamento si chiede a ogni Tab, e spogliare migliaia di nomi costa
  secondi. Durante la costruzione, ciò che si è trovato è una risposta corta ma
  non sbagliata, perché si aggiungono directory intere; una lista vuota invece
  è sbagliata, e allora si percorre subito. Si ricostruisce quando
  `manpage-path` cambia.
+ *Il catalogo dell'editor usa i file dichiarati.* Include i file distribuiti
  dall'editor e risolve i percorsi dei manuali rispetto alla cartella di
  ciascun plugin. Il prompt di sistema avvia l'indice di sistema quando serve.

=== `menus` <mod-menus>

Riempie la barra con File, Edit, Buffers e Help e il menu contestuale di ogni
buffer con Undo, Redo, Cut, Copy, Paste e Select All, lega `<f10>` a `menu-bar-open`
e `S-<f10>` a `context-menu-open`, e definisce le facce `menu`,
`menu-selected` e `menu-disabled` con cui la TUI disegna (@menu).

+ *Buffers è una voce generata.* `menus--buffer-entries` elenca i buffer di
  `listed-buffer-names` (@agganci-tab) ogni volta che il menu si apre, il
  corrente segnato, il prompt escluso; ogni voce è la forma
  `(switch-to-buffer NOME)`.
+ *Edit non ripete i commenti.* Commentare dipende dal linguaggio: le voci
  stanno nel menu di ogni modo di un linguaggio, che sa come si commenta.
+ *Le voci dei modi stanno nei loro moduli.* `lsp` aggiunge le sue al menu di
  `lsp-mode` e il menu LSP alla barra, ogni elenco (dired, la lista dei
  buffer, compile, occur, le segnalazioni, l'aiuto, il manuale, i temi,
  l'uscita della shell) mette il suo menu sulla barra e dice il suo
  `double-click-command` accanto al suo `<ret>`, e ogni modo di un linguaggio
  ha il suo menu, con la build alla radice del progetto
  (`project-compile-command`) o il file eseguito (`compile-buffer-file`): chi
  toglie un modulo toglie anche le sue voci.

=== `occur` <mod-occur>

`M-s o` elenca le righe del buffer che corrispondono a un modello, `M-s g`
quelle dei file sotto una directory.

+ *Il modulo è solo la vista.* `occur--scan` e `grep--scan` trovano le
  corrispondenze e le attaccano all'elenco come lista di risultati
  (@risultati), che `results-visit` e `next-error` leggono; qui si decide quale
  finestra mostra l'elenco e che cosa fanno i suoi tasti.
+ *I tasti per percorrere sono in Rust.* Nessun produttore di liste dipende da
  questo modulo.
+ *La riga si conta, non si legge.* Un percorso con i due punti si legge in due
  modi, e la voce sa già dov'è.
+ *Nominare le facce dei segni li accende.* Il percorso le cerca per nome, e
  con facce che nessuno ha nominato non segna nulla.

=== `overwrite` <mod-overwrite>

`overwrite-mode`: un modo minore (@modi-minori) con l'etichetta `Ovwrt`, sul
tasto Ins della keymap globale. Il modulo fa il modo e lega il tasto; che cosa
succede a un carattere scritto lo decide `self-insert`, che legge il modo nel
buffer (@primitive-modifica).

+ *In `self-insert`, non su `post-self-insert-hook`.* Uno hook vedrebbe il
  carattere già inserito e dovrebbe togliere quello dopo: due modifiche da
  ricucire in un passo di undo, un conteggio (`C-u 3 x`) da ricostruire, e un
  ordine da decidere con `electric-pair`, che sta sullo stesso hook. Nella
  primitiva è una sostituzione sola, fatta prima che gli hook girino.
+ *Fino alla fine della riga.* Un carattere scritto in fondo a una riga si
  aggiunge: sostituire l'a capo unirebbe due righe scrivendo una lettera.

=== `preview` <mod-preview>

Mentre il prompt di un comando di `preview-commands` è aperto, ciò che si
scrive si disegna nel buffer come testo virtuale, che non cambia nulla, e se ne
va quando il prompt si chiude. Oggi il comando è uno, `string-rectangle`.

+ *Il solo che conosce entrambi.* `string-rectangle` e `make-virtual-text` non
  sanno l'uno dell'altro; il modulo, su `post-command-hook` per ogni modo,
  li unisce, e `pending-command` dice a quale comando appartiene il prompt
  aperto.
+ *Ridisegnata intera.* A ogni cambiamento si cancella e si ridisegna: poche
  righe, e nulla che possa divergere; un prompt invariato costa un confronto.
+ *Un aspetto riconoscibile.* Attenuato e uguale in ogni modo: chi guarda non
  deve mai chiedersi se ciò che vede è nel file.

=== `project` <mod-project>

Un progetto è una directory radice e ciò che sta sotto. Il modulo trova la
radice del file del buffer corrente, ricorda i progetti in cui si è lavorato e
lega a `C-x p` i comandi che lavorano lì: `project-find-file`,
`project-find-recent-file`, `project-grep`, `project-grep-regexp`,
`project-findings`, `project-compile`, `project-shell-command`,
`project-switch`, e quelli sui buffer del progetto:
`project-switch-to-buffer`, `project-eshell`, `project-dired`,
`project-kill-buffers`. È tutto in
Lisp, sopra tre mattoni del nucleo che non sanno nulla di progetti: la
risalita ai marcatori (@risalita), la directory per una chiamata
(@directory-di-lavoro) e i valori tenuti nella sessione (@memoria); il quarto,
l'indice dei file (@indice-file), dà i candidati di `project-find-file`. Con
`project-tab-mode` ogni progetto ha anche la sua tab (@tab-progetti).

`project-root` cerca prima tra le radici dichiarate a mano --- `project-roots`
e quelle che `project-declare-root` tiene nella sessione sotto
`project-declared-roots` ---, per prefisso del percorso, senza disco; poi
chiede a `locate-dominating-file` una voce di `project-markers` alla volta.
La risposta è una directory, nil o `timeout`, come quella della primitiva.
I progetti noti stanno nella sessione sotto `project-known`, il più recente
per primo.

+ *Le voci dei marcatori in ordine, la più vicina dentro una voce.* Una voce è
  un nome o una lista di nomi, e la prima voce che trova qualcosa decide:
  `.git` in testa vince su un `Cargo.toml` più vicino, e il progetto di un
  repository con più crate è il repository. Dentro una voce vince la
  directory più vicina, che è la sola risposta che la risalita dà per più
  nomi insieme. Scartato: una lista piatta con la più vicina che vince, che
  fa di ogni crate un progetto; e due variabili, una per il controllo di
  versione e una per il resto, che non dicono che cosa vince tra `.hg` e
  `.git`.
+ *La radice dichiarata vince sui marcatori.* Dichiararla è la correzione
  di una risposta sbagliata dei marcatori, e non correggerebbe nulla se un
  `.git` più in alto la battesse. Tra due dichiarate vince la più vicina. Il
  confronto è per prefisso di una directory che finisce con il separatore,
  così `~/src/app/` non contiene `~/src/apple`.
+ *Un `timeout` non si scavalca.* Se il disco non ha risposto per una voce,
  una voce dopo non può decidere: potrebbe battere una risposta che arriva.
  Il comando lo dice e non fa nulla; la risalita resta in corso e la domanda
  successiva trova la risposta ricordata.
+ *Prima si chiede, poi si entra in `with-directory`.* La risposta a un
  prompt arriva dopo che la chiamata è tornata, e girerebbe nella directory
  di lavoro (@directory-di-lavoro). `project--ask-and-run` apre il prompt e,
  nella callback, chiama `grep`, `compile` o `shell-command` dentro
  `with-directory`: ciò che fanno partire tiene la radice fino alla fine, e
  l'uscita di una compilazione la tiene per `g` e per i percorsi relativi.
+ *`project-find-file` passa la radice, non una directory di ambito.* Il
  completamento chiede l'indice a ogni Tab, dopo il ritorno: la radice sta in
  `project--find-root`, come `dired-find-recursive` tiene la sua, e le regole
  di esclusione sono le impostazioni di quel comando, perché i due offrano
  gli stessi file.
+ *Noto per uso, non per apertura.* Un progetto diventa noto quando un
  comando `C-x p` vi gira o quando lo si dichiara: la lista di `C-x p p` è
  quella dei progetti in cui si è lavorato, non di ogni repository da cui si
  è aperto un file per leggerlo. La radice di un file aperto si cerca
  comunque, per gli hook (@progetto-di-un-file), ma non lo fa noto.
  `project-switch` fa noto il progetto scelto prima di chiedere che cosa
  farvi.
+ *Nessun progetto corrente.* La radice si trova di nuovo a ogni comando,
  dal buffer in cui si è, e le risposte ricordate della risalita la rendono
  economica: non c'è uno stato da tenere allineato con il buffer. Con
  `project-tab-mode` acceso, e solo allora, la tab scelta dà il suo progetto
  al buffer che non ne ha uno (@tab-progetti).

Il modulo è anche il punto in cui gli altri si incontrano: richiede `dired`,
`occur`, `shell`, `compile`, `eshell` e `findings`, e ogni comando `C-x p` è
un comando di uno di loro chiamato alla radice. Gli altri moduli non sanno
nulla di progetti; `lsp` chiede la radice di un file all'hook
`lsp-root-functions` e, se nessuna funzione risponde, a `project-root`.

+ *L'orchestrazione sta in `project`, i moduli restano separati.* `C-x p`
  richiede ciò che lega, e i tasti funzionano qualunque modulo carichi
  `init.lisp`. Scartato: far chiedere `project-root` a `grep`, `compile` o
  `eshell` stessi, che legherebbe ogni modulo a `project` e cambierebbe ciò
  che fanno i loro tasti dentro un progetto: `M-s g` cerca dalla directory
  del buffer, `C-x p g` dalla radice.
+ *`project-with-root` forza la radice per la durata di una chiamata.* Lo
  scope è lessicale (il manuale dell'interprete, «Lo scope è lessicale»): un
  `let` non cambierebbe ciò che `project-root` legge. La radice sta in
  `project--forced-root`, impostata con `setq` e rimessa com'era da
  `unwind-protect` anche se la funzione fallisce; `project-root` senza
  argomento la guarda prima della radice rivendicata del buffer. Vale solo
  finché la chiamata non torna: i comandi `C-x p` catturano la radice nelle
  callback dei loro prompt, gli altri no, e per questo `C-x p p` offre
  soltanto comandi `C-x p`. La funzione gira anche dentro `with-directory`,
  così ciò che parte senza chiedere parte alla radice.
+ *`C-x p p` chiede un tasto con una mappa transitoria.* Scelto il
  progetto, `set-transient-keymap` mette su una domanda (@domande) con un
  tasto per ogni voce di `project-switch-commands` e `C-g` ed Escape per
  uscire: viene prima di ogni altra mappa, e un tasto che non è una risposta
  non fa nulla. Scartati: `read-key-sequence`, che attraversa le mappe del
  buffer e nel modo normale di Vim aspetterebbe il resto di `g` o `d`, che
  lì sono prefissi; un prompt con il completamento, che vuole il nome e
  Invio. Una voce che è un solo comando lo esegue senza chiedere.

I buffer di un progetto non sono una lista tenuta dal modulo: `project-buffers`
li trova quando serve, con `project-buffer-p` su ogni buffer. Un buffer
appartiene al progetto della sua directory (@directory-di-lavoro) --- per un
file, quello del file --- salvo i buffer dell'editor che
`project-buffer-ignore` nomina e quelli di ruolo `prompt` o `completion`. Un
buffer può essere rivendicato: `project-claim-buffer` gli mette la radice
sotto la chiave `project-root` dei suoi dati e, se non ha file, gliela dà
come directory. Un buffer rivendicato appartiene a quel progetto dovunque
vada la sua directory, e `project-root` senza argomento risponde con quella
radice: la shell di `C-x p e`, `*NOME-eshell*`, dopo un `cd /tmp` resta del
progetto; l'uscita di `C-x p c`, `*NOME-compile*`, è rivendicata allo stesso
modo da `project--compile-at`.

La rivendicazione per nome è di `project-claim-mode`, un interruttore del
modulo spento all'avvio. Acceso, mette `project--claim-by-name` su
`buffer-created-hook` e su `after-rename-buffer-hook`, che il nucleo esegue
dopo `rename-buffer` e dopo un `write-file` che cambia nome al buffer; spento,
li toglie, e `project-buffer-p` smette di leggere le regole. La funzione
rivendica un buffer senza file, non ancora rivendicato, quando il suo nome
risponde a una delle regole di `project-buffer-name-rules`, espressioni
regolari in cui `%p` è il nome del progetto in cui il buffer si trova,
trovato dalla directory ereditata.

+ *Trovati, non registrati.* Una lista dei buffer di ogni progetto andrebbe
  aggiornata a ogni creazione, chiusura, rinomina, `cd` e `write-file`;
  derivata dalla directory, è giusta per costruzione, e costa una risalita
  ricordata per buffer quando la si chiede.
+ *Le regole sui nomi agiscono alla nascita e alla rinomina.* Rivendicare un
  buffer allora gli dà la radice come directory prima che qualcuno lo usi;
  una regola letta a ogni domanda lo darebbe al progetto senza spostarlo.
  Con il modo acceso `project-buffer-p` le legge comunque, perché un buffer
  che ha quel nome resti del progetto anche se è nato altrove.
+ *Prima il nome, poi il disco.* I buffer nascono di continuo --- un
  minibuffer a ogni prompt, liste, aiuti --- e cercare la radice per
  ognuno costerebbe una risalita, fino a `locate-dominating-file-timeout`
  su un disco lento. `project--could-be-named-p` prova le regole con `%p`
  fatto `.+`: solo un nome che potrebbe essere di un progetto fa cercare la
  radice. Prima ancora sono scartati i ruoli `prompt` e `completion` e i
  nomi di `project-buffer-ignore`.
+ *Un modo del modulo, non dell'editor.* Il nucleo dà soltanto i due hook;
  che cosa farne lo decide `project`, e chi non vuole che i nomi spostino i
  buffer non accende nulla.
+ *`C-x p k` chiede una volta.* Un `y-or-n` sull'insieme, poi un solo
  `yes-or-no` per quelli con modifiche non salvate, e
  `kill-buffer-without-saving` per ciò che è stato confermato:
  `close-buffer` chiederebbe di nuovo per ognuno.

==== Di quale progetto è un file <progetto-di-un-file>

Chi vuole sapere di quale progetto è un buffer lo chiede a
`project-of-buffer`, che legge la risposta tenuta in `project--found` e la
rifà solo se la chiave è cambiata: la radice, nil per un buffer di nessun
progetto o dell'editor, `timeout` finché il disco non ha risposto.
`project-file-p` dice se un file è di un progetto confrontando la radice che
`project-root` trova per il file con quella data: un file di un progetto
dentro un altro è solo di quello interno, come un buffer.

Chi vuole saperlo nel momento in cui lo si sa --- un server da avviare, le
impostazioni di un progetto da leggere --- mette una funzione su uno dei due
hook che il modulo dichiara con `define-hook` (@hook):

- *`project-file-functions`*, dei buffer, chiamato nel buffer di un file con
  la sua radice, o nil, da `project--announce`: su `find-file-hook`,
  all'apertura, dopo il modo maggiore; su `after-set-visited-file-name-hook`,
  quando il buffer passa a un altro file, come con `C-x C-w`; e, se il disco
  non aveva risposto, da `post-command-hook` dopo un comando che segue. I
  buffer che aspettano stanno in `project--waiting`, e
  `project--after-command` li richiede tutti, con una risalita ricordata per
  ognuno: quando la risposta arriva l'hook gira, una volta. Un buffer chiuso
  mentre aspetta esce dalla lista da `after-close-hook`.
- *`project-change-functions`*, globale, chiamato con la radice e quella di
  prima quando la finestra scelta arriva a mostrare un buffer di un altro
  progetto. `project--follow` sta su `window-buffer-change-functions` e su
  `window-selection-change-functions`, che il nucleo esegue alla fine di un
  comando e in `tick` (@hook), e confronta il progetto del buffer della
  finestra scelta, `(window-buffer)`, con `project--shown`, quello dell'ultima
  volta. I buffer di nessun progetto per `project-buffer-ignore` e quelli il
  cui disco non ha risposto lasciano il progetto dov'era; per questi
  `project--shown-waiting` fa ripetere il confronto dopo il comando seguente.

`project--shown` non è un progetto corrente: nessun comando lo legge, e la
radice resta quella che `project-root` trova dal buffer in cui si è. Serve
solo a non ripetere l'hook per lo stesso progetto.

Perché `project-file-functions` senta di ogni file, `default-configuration`
carica il modulo con il primo file aperto: mette su `find-file-hook`
`project--announce`, che `use-package` dichiara con `:autoload`, e il primo
`find-file` carica `project.lisp` e annuncia il file. Il caricamento costa
circa 9 ms con l'editor compilato in release, una volta. Le funzioni di
`init.lisp` si aggiungono con `with-eval-after-load`, che le mette prima che
il primo file sia annunciato.

`project_tests` prova la radice di un buffer e di un file, anche in un
progetto dentro un altro, l'hook a un'apertura, a un file di nessun progetto
e a un `write-file` in un altro progetto, il disco lento con
`project--marked-above` che risponde `timeout` finché il test non lo
libera, e il cambio di progetto della finestra scelta, `*scratch*` compreso;
`loading_tests` prova che `default-configuration` carica il modulo con il
primo file e che una funzione aggiunta con `with-eval-after-load` lo sente.

+ *Funzioni e hook, non uno stato.* Le due domande, «di quale progetto è» e
  «quando lo si sa», hanno due risposte: le funzioni leggono ciò che il
  buffer tiene già per `project-buffers`, e non costano una risalita; gli
  hook dicono il momento, che un modulo da solo non saprebbe scegliere, con
  un disco lento di mezzo. Scartati: una variabile del progetto corrente,
  da tenere allineata a ogni cambio di buffer, finestra e tab; e lasciare a
  ogni modulo il suo `find-file-hook`, che con un disco lento dovrebbe
  tenere una sua lista di attesa, come `lsp` tiene `lsp--waiting`.
+ *Il buffer, non il file.* L'hook gira nel buffer, e la risposta è quella
  di `project-of-buffer`: un buffer rivendicato da un progetto è di quello,
  dovunque sia il suo file. Scartato: chiedere `project-root` del file, che
  per lo stesso buffer darebbe una risposta diversa da `project-buffers`.
+ *Il progetto della finestra scelta, saltando i buffer dell'editor.* Passare
  da un file di rsedit a `*Help*` e tornare non cambia il lavoro; un file di
  nessun progetto sì, e l'hook gira con nil. Scartato: il progetto del
  buffer corrente, che cambia durante un comando a ogni
  `with-current-buffer`.
+ *Caricato al primo file.* Tenuto pigro fino al primo `C-x p`, il modulo non
  saprebbe dei file aperti prima. Il primo file è il momento in cui serve, e
  un editor aperto su nessun file non lo carica.

==== Un server per i file dei progetti <lsp-progetti>

`project-lsp-mode`, spento all'avvio, dà `lsp-mode` ai file dei progetti
mentre si aprono, nei linguaggi il cui server è installato. È del modulo dei
progetti, e usa `lsp` soltanto attraverso due funzioni pubbliche:
`lsp-server-available-p`, che dice se un modo maggiore ha una voce in
`lsp-servers` il cui programma `executable-find` trova, e il modo minore
stesso. Acceso, mette `project--lsp-file` su `project-file-functions` e
`project--lsp-mode-changed` su `after-change-major-mode-hook`, per un modo
maggiore cambiato dopo l'apertura, e li applica ai file già aperti; spento,
li toglie e spegne `lsp-mode` nei buffer che hanno `project--lsp` nei dati,
quelli in cui lo ha acceso lui. Senza il modulo `lsp` --- né caricato né
dichiarato con `:autoload`, come lo dichiara `default-configuration` ---
rifiuta, e lo dice.

Il server non si sceglie qui: `lsp-mode` acceso nel buffer chiede a
`lsp--server-for` quello della coppia (nome della voce, radice), e il primo
file del progetto e del linguaggio lo avvia, gli altri lo condividono
(@mod-lsp). La radice di `lsp` è quella di `project-root`, salvo una funzione
di `lsp-root-functions`, e coincide con quella dell'hook.

`executable-find` è una primitiva di `remote.rs`: sulla macchina della
directory di lavoro, qui cerca il programma nelle directory del `PATH` di
`getenv`, con `find_executable` di `local.rs`, e risponde con il percorso;
su un'altra macchina chiede `Executables` all'agente (@remoto-processi) e
risponde con il nome, che è ciò che fa partire il programma lì. Un nome con
una directory è il file che nomina, e si cerca solo qui. Una macchina che non
risponde subito dà nil, come `host-executables`.

`lsp_tests` prova, con il server finto dei suoi test, due file di un
progetto che condividono un server avviato una volta, un file fuori da ogni
progetto e uno di un linguaggio il cui programma non c'è, che restano senza
`lsp-mode`, e il modo acceso e spento con un buffer in cui `lsp-mode` era
acceso a mano; `project_tests` il rifiuto senza il modulo, e `remote_tests`
`executable-find` qui, su una macchina remota e su una che si sta
connettendo.

+ *Nel modulo dei progetti, non in `lsp`.* Che cosa sia un file di un
  progetto lo sa `project`; `lsp` sa avviare un server per un buffer, e
  resta usabile senza progetti, con `minor-mode-enable` per modo. Scartato:
  un'opzione di `lsp` che chiedesse a `project`, che legherebbe i due moduli
  nell'altro verso.
+ *La voce e il programma.* Una voce di `lsp-servers` c'è per molti
  linguaggi, installati o no: accendere `lsp-mode` solo per la voce farebbe
  un errore del server a ogni file di un linguaggio senza server. Con
  `executable-find` un file di quel linguaggio non riceve niente, in
  silenzio. Scartato: chiedere al server se parte, che costa un processo e
  un errore per ogni file.
+ *Toglie solo ciò che ha dato.* Spento, il modo spegne `lsp-mode` nei
  buffer segnati con `project--lsp`; dove l'utente lo ha acceso a mano, o
  dove lo accende `minor-mode-enable`, resta.

==== Le tab dei progetti <tab-progetti>

Con `project-tab-mode` acceso ogni progetto ha la sua tab (@le-tab). Spento
--- il default --- il modulo è quello dei paragrafi precedenti, e le tab sono
solo tab. Tutto sta in `project.lisp`, sopra i dati e i tre hook delle tab e
i tre agganci dei moduli (@agganci-tab): il nucleo non sa che cosa sia un
progetto, e l'interprete non cambia.

#ref-table(
  columns: (5.0cm, 1.8cm, 1fr),
  header: ([Variabile], [Default], [Effetto]),
  [`project-tab-mode`], [nil], [Con t, `C-x p p` apre il progetto nella sua tab, associata al progetto. Le altre variabili contano solo nelle tab di un progetto, e solo finché questa è t. Il comando dello stesso nome la cambia e basta.],
  [`project-tab-buffers`], [t], [In una tab di progetto `C-x b`, `C-x C-b`, il menu Buffers e il completamento offrono i buffer del progetto e, dopo, quelli che le finestre della tab mostrano o hanno mostrato; `C-u C-x b` li offre tutti.],
  [`project-tab-shells`], [t], [In una tab di progetto `M-x eshell` fa ciò che fa `C-x p e`, `C-c c` ciò che fa `C-x p c` e `M-!` ciò che fa `C-x p !`, per il progetto della tab, qualunque sia il buffer corrente: la shell `*NOME-eshell*`, le uscite `*NOME-compile*` e `*NOME-shell*`.],
  [`project-tab-results`], [t], [Ogni tab di progetto ha la sua lista per `M-g n`; le tab di nessun progetto ne condividono una.],
  [`project-tab-new-tab`], [`project`], [Che cosa è una tab fatta da una tab di progetto, come la fa `C-x t 2`: con `project` un'altra tab dello stesso progetto; con nil una tab di nessun progetto.],
  [`project-tab-kill-buffers`], [`ask`], [Chiudendo l'ultima tab di un progetto, chiede una volta se chiudere anche i buffer del progetto, come `C-x p k`; con nil non chiede.],
)

Le variabili si leggono a ogni uso: cambiarle con `M-:` o in `init.lisp` ha
effetto subito. Le funzioni degli hook e degli agganci si installano quando il
modulo si carica, e non fanno nulla finché `project-tab-mode` è nil: spento a
metà lavoro, le tab dei progetti tornano tab normali e tengono la loro
associazione, che vale di nuovo quando lo si riaccende.

- *L'associazione.* Una tab è di un progetto quando ha la sua radice nei dati,
  `(tab-put 'project-root ROOT)`; `project-tab-root` la legge, e risponde nil
  con il modo spento. Più tab possono essere dello stesso progetto.
- *`C-x p p`.* Con il modo acceso, scelto il progetto, `project--switch-to`
  cerca con `project--tab-of` la tab del progetto scelta più di recente
  (`tab-list` con RECENT) e, se c'è, la sceglie, e il comando finisce.
  Altrimenti `project--make-tab` fa una tab con il nome che
  `project--tab-name` le dà --- quello del progetto, o con `<2>`, `<3>` se una
  tab ha già quel nome ---, la associa, la lascia senza lista per `M-g n`, e
  `project--switch-run` chiede il tasto come senza tab: il comando gira lì.
  Mentre fa la tab, `project--tab-for` tiene la radice, così
  `after-make-tab-hook` non le dà il progetto della tab da cui nasce.
- *La radice.* `project-root` senza argomento, dopo la radice forzata, quella
  rivendicata dal buffer e quella della sua directory, risponde per ultimo con
  `project-tab-root`. In una tab di progetto anche `*scratch*` e `*Help*`
  lavorano per il progetto: `C-x p f` lì cerca i suoi file.
- *I buffer elencati.* `project--listed-buffers`, su
  `listed-buffers-functions`, in una tab di progetto dà i buffer del
  progetto e, dopo, gli altri che le finestre della tab mostrano o hanno
  nella storia (`window-list`, `window-buffer`, `window-history`,
  @primitive-finestre), tranne i prompt: `*Help*` o un file di un altro
  progetto visti lì si ritrovano con `C-x b`. `project--collect` fa le due
  parti in un passo sui buffer, con i nomi delle finestre in una mappa
  (`project--tab-shown`). Nelle altre tab risponde `nil`, e decide la funzione
  dopo, o nessuna: tutti i buffer.
- *Il buffer da cui la tab nasce.* Una tab nuova mostra il buffer corrente
  della tab da cui nasce, e il primo buffer mostrato lo mette nella storia:
  dopo `C-x p p` da un file di un altro progetto, quel file sarebbe offerto
  nella tab nuova senza esservi mai stato scelto. `project--make-tab` e
  `project--tab-made` lo tengono nei dati della tab, sotto
  `project-tab-start`, e `project--tab-shown` lo salta finché è l'ultimo,
  il più vecchio, di una storia: mostrato di nuovo, torna in testa e conta.
- *La shell e la compilazione.* Su `eshell-open-functions` e
  `compile-run-functions` stanno `project--tab-eshell` e
  `project--tab-compile`, che in una tab di progetto fanno `project-eshell` e
  `project--compile-at` dentro `project-with-root` della radice della tab, e
  altrove rispondono nil. Su `shell-command-run-functions` sta
  `project--tab-shell`, che fa lo stesso per
  `M-!` con `project--shell-at`: il comando gira alla radice della tab, in
  `*NOME-shell*`, l'uscita dei comandi del progetto che anche `C-x p !` usa.
  Le build di due progetti, ognuna nella sua uscita, riportano insieme i loro
  posti (@mod-compile).
- *I risultati.* `project--tab-selected`, su `after-select-tab-hook`, salva
  `(results-buffer)` nei dati della tab lasciata, sotto `project-results`, se
  è di un progetto, o in `project--shared-results` per le tab di nessun
  progetto; poi rimette con `set-results-buffer` la lista della tab arrivata,
  o nessuna se il suo buffer non c'è più (`project--put-results`). Tra due
  tab di nessun progetto non fa nulla.
- *`C-x t 2`.* `project--tab-made`, su `after-make-tab-hook`, se
  `previous-tab` è di un progetto e `project-tab-new-tab` è `project`, dà alla
  tab nuova la stessa radice e la lista di `M-g n` di quella, e la chiama come
  il progetto con un numero quando ha il nome di difetto, un numero: una tab
  fatta con un nome, come la fa `C-x t RET`, lo tiene.
- *La chiusura.* `project--tab-closing`, su `before-close-tab-hook`, se
  `closing-tab` è l'ultima tab del suo progetto e `project-tab-kill-buffers`
  è `ask`, chiede con `project--ask-kill`, la stessa domanda di `C-x p k`. La
  domanda è una mappa transitoria (@domande), non un prompt: la tab si chiude
  subito, e i buffer se ne vanno alla risposta.

#estratto("../lisp/features/project.lisp")[
```lisp
(defun project-tab-root (&optional tab)
  (and project-tab-mode (tab-get 'project-root tab)))

(defun project--listed-buffers ()
  (let ((root (and project-tab-buffers (project-tab-root))))
    (if root (project--collect root (project--tab-shown)))))

(add-hook nil "listed-buffers-functions" 'project--listed-buffers)
```
]

#figure(
  canvas(height: 6.2cm)[
    #lane(1.3cm, 0.1cm, 6.0cm, [utente], w: 2.0cm)
    #lane(5.2cm, 0.1cm, 6.0cm, [`buffer-list`], w: 2.4cm)
    #lane(9.2cm, 0.1cm, 6.0cm, [`project.lisp`], w: 2.6cm)
    #lane(13.4cm, 0.1cm, 6.0cm, [nucleo], w: 2.4cm)

    #msg(1.3cm, 9.2cm, 1.4cm, [`C-x p p`, poi `rsedit`])
    #msg(9.2cm, 13.4cm, 2.0cm, [`tab-new`, `tab-put`])
    #self-msg(9.2cm, 2.35cm, [chiede il comando,\ come senza tab])
    #msg(1.3cm, 5.2cm, 3.7cm, [`C-x b`])
    #msg(5.2cm, 9.2cm, 4.3cm, [`listed-buffers-functions`])
    #msg(9.2cm, 5.2cm, 4.9cm, [`project-buffers` della tab], dash: "dashed")
    #self-msg(5.2cm, 5.2cm, [offre solo\ quei buffer])
  ],
  caption: [
    Una tab di progetto, tutta nel modulo dei progetti. Il nucleo crea la tab e
    ne conserva i dati; quali buffer offrire lo decide `project.lisp`,
    attraverso l'aggancio che `buffer-list` interroga.
  ],
)

Elencare i buffer di un progetto è il solo costo da guardare, e `C-x b` lo
paga una volta, quando il prompt si apre (@agganci-tab). `project-buffers`
chiede di ogni nome una volta sola a `project--belongs-p`, che non controlla
che il buffer ci sia: `project-buffer-p`, che lo controlla con `member` su
`all-buffer-names`, chiamato per ogni nome renderebbe l'elenco quadratico nel
numero dei buffer.

Ciò che un buffer è per i progetti sta nei suoi dati, sotto `project--found`:
`ignored`, se `project-buffer-ignore` o il ruolo dicono che non è di nessuno,
la radice che lo ha reclamato, o quella del suo file o della sua directory, o
nil. `project--found` lo rifà solo quando cambia la chiave che gli sta
accanto: il numero di `project--generation`, il nome del buffer e il suo
posto, cioè la radice che lo ha reclamato, o il file, o la directory. Il
numero si sposta quando cambiano `project-markers`, `project-roots`, le
radici dichiarate nella sessione o `project-buffer-ignore`, confrontati con
`equal` una volta per elenco, e quando `locate-dominating-file-forget`
dimentica le risposte del disco, cosa che dice
`locate-dominating-file-generation` (@risalita). Così una scrittura con
`write-file`, un `cd` o una radice dichiarata spostano il buffer, e l'elenco
legge un dato per buffer, senza risalite e senza espressioni regolari. Una
risposta `timeout` non si tiene. Le regole di `project-buffer-name-rules`,
con `project-claim-mode`, si fanno per la radice una volta per elenco, non
per ogni buffer.

Anche la proposta di `C-x b`, `listed-other-buffer`, percorre i buffer
recenti fino al primo offerto: in una tab di progetto i più recenti possono
essere di un altro progetto, e `member` su ognuno costerebbe il prodotto dei
due elenchi. Dopo otto nomi non offerti, gli offerti vanno in una mappa.

La suite dell'editor (`PERFORMANCE.md`) lo misura nella sezione PROJECT TABS:
due progetti di 200 file aperti, `C-x b` in una tab di uno dei due e in una
tab di nessun progetto, e `project-buffers` accanto a `project-buffer-p` su
ogni nome. Il completamento, che legge le parole dei buffer offerti, in una
tab di progetto ne legge meno.

`project_tests` prova due progetti in due tab: la tab fatta da `C-x p p` e
scelta di nuovo senza domande, il nome con `<2>`, i buffer offerti da
`C-x b`, da `C-u C-x b` e da `C-x C-b`, la radice di `*scratch*`, la shell e
la compilazione, la lista di `M-g n` di ogni tab, `C-x t 2`, la chiusura
dell'ultima tab di un progetto, e il modo spento a metà, con le tab che
tornano normali e di nuovo dei progetti quando lo si riaccende.

+ *Le tab dei progetti nel modulo dei progetti.* Il nucleo dà tab, dati e
  hook (@decisioni-tab), e il modulo dei progetti decide. Scartati: aree di
  lavoro nel nucleo, con i loro buffer; e un'area comune per le tab normali
  accanto a quelle dei progetti, un concetto in più per riavere l'editor
  senza tab.
+ *A runtime, con variabili.* Ogni comportamento delle tab dei progetti ha la
  sua variabile, letta a ogni uso: si accende e si spegne senza ricaricare
  nulla, e spento il modulo è quello senza tab. Il comando
  `project-tab-mode` cambia la variabile e basta. Scartato: un modo minore
  che installa e toglie agganci e hook, e che a ogni cambio rischia di
  lasciarne indietro uno.
+ *I buffer di una tab trovati, non registrati.* Quali buffer offre una tab di
  progetto lo decide `project-buffers`, la stessa regola di `C-x p b`: un file
  del progetto aperto in un'altra tab è del progetto anche lì. Scartato: una
  lista per tab tenuta dal nucleo, stato in più da tenere allineato a ogni
  rinomina e chiusura, che non saprebbe dei file del progetto aperti altrove.
+ *`M-x eshell` e `C-c c` come i comandi del progetto.* In una tab di
  progetto fanno ciò che fanno `C-x p e` e `C-x p c` per il progetto della
  tab. Scartato: dare loro solo un nome di buffer, che lascerebbe partire la
  shell nella directory del buffer corrente, `*scratch*` compreso.
+ *Gli agganci tengono la funzione di prima.* Nelle tab di nessun progetto
  risponde quella che c'era quando il modulo si è caricato, e un secondo
  caricamento non mette il modulo davanti a se stesso. Scartato: prendere il
  posto dell'aggancio, che toglierebbe a un modulo caricato prima ciò che
  decideva.
+ *`C-x p p` su un progetto con la sua tab la sceglie e basta.* Si torna a un
  lavoro come si cambia tab. Per una tab nuova resta la domanda del comando,
  perché la tab nuova ha bisogno di qualcosa da mostrare. Scartato: chiedere
  il comando anche quando la tab c'è già.
+ *`C-x t 2` da una tab di progetto, dello stesso progetto, per difetto.*
  Un'altra disposizione dello stesso lavoro è il caso comune, e la tab nuova
  parte dalla lista di `M-g n` di quella; con `project-tab-new-tab` nil è una
  tab di nessun progetto. Una tab fatta con un nome lo tiene. Scartati:
  deciderlo nel nucleo, che dei progetti non sa nulla; e rinominare ogni tab
  nuova, che toglierebbe il nome chiesto con `C-x t RET`.
+ *Una tab di `C-x p p` parte senza lista.* La lista di `M-g n` della tab da
  cui si viene è di un altro lavoro. Scartato: tenerla, che farebbe
  percorrere a `M-g n` i risultati di un altro progetto.
+ *Il progetto della tab risponde per ultimo.* `project-root` guarda prima il
  buffer: un file di un altro progetto aperto qui resta di quel progetto. La
  tab dà il suo solo a chi non ne ha uno.
+ *L'ultima tab di un progetto chiede dei buffer.* Chiudere una tab non chiude
  i buffer (@decisioni-tab); quando se ne va l'ultima tab di un progetto,
  il modulo chiede una volta, come `C-x p k`. Scartato: chiuderli sempre, che
  perderebbe una shell al primo `C-x t 0`.

=== `recent-files` <mod-recent-files>

`M-g r` apre uno dei file che `recent-files` elenca: un prompt con il
completamento su `fuzzy-filter`, come `C-x b`, e `find-file` sul percorso
scelto. La lista e la sua memoria tra un avvio e l'altro sono dell'editor
(@memoria); il modulo è solo il comando e il suo tasto.

+ *Un tasto sotto `M-g`.* `C-x C-r`, dove molti mettono questo comando in
  Emacs, è già di `dired-find-recursive`, e `C-c` seguito da una lettera è
  lasciato a chi usa l'editor. `M-g` è il prefisso degli spostamenti verso
  un posto, `M-g g` verso una riga e `M-g n` verso un errore: `M-g r` va
  verso un file recente.
+ *Un file che non c'è più resta nella lista.* Controllarli tutti a ogni
  apertura del prompt vorrebbe dire una `stat` per file, anche su un disco di
  rete lento; aprirne uno sparito dà un buffer vuoto, come `C-x C-f` su un
  percorso che non esiste.

=== `risp-repl` <mod-risp-repl>

`M-x risp-repl` apre `*risp*`, un buffer in `risp-mode` dove `C-j` valuta il
blocco di espressioni che finisce al punto e ne scrive il valore sotto, in una
riga di commento: il `*scratch*` di Emacs con `eval-print-last-sexp`. Il
modulo è tutto in Lisp, sopra `backward-sexp`, `forward-sexp`, `syntax-ppss` ed
`eval-string-top-level`, la stessa valutazione di `M-:` (@mod-minibuffer).

+ *Una mappa locale, non un modo maggiore.* I modi non ereditano: un modo
  `risp-repl-mode` dovrebbe ripetere la colorazione, la tabella e
  l'indentazione di `risp-mode`, o dividerle in una funzione da chiamare per
  due modi. `risp-repl-map` è un modo creato solo per la sua mappa, che
  `set-local-keymap` dà al buffer, il cui modo resta `risp-mode`; per la
  stessa via `risp-repl-mode` la dà a qualunque buffer. Il prezzo è che la
  mappa locale è una sola: dove Vim è acceso, le sue mappe prendono il posto
  di questa.
+ *Il blocco si trova per espressioni, non per righe.* Da `backward-sexp` in
  `backward-sexp`, ci si ferma quando fra due espressioni c'è una riga vuota o
  un valore scritto (`;; =>`, `;; !!`): una riga vuota dentro una `defun` non
  la spezza, perché `backward-sexp` la salta per intero, e un valore scritto
  chiude il blocco di sopra senza un segnaposto nel buffer. Scartato: un
  marcatore della fine dell'ultimo output, come fa ielm, che non sopravvive a
  un taglio o a un salvataggio su file.
+ *Una forma alla volta.* `eval-string-top-level` legge una sola espressione:
  il modulo divide il blocco con `forward-sexp` e le valuta in ordine,
  fermandosi alla prima che fallisce, così il resto non gira su uno stato a
  metà.
+ *Il valore va nel buffer da cui si è partiti.* Se la valutazione rende
  corrente un altro buffer, la riga va nell'area dell'eco: tornare a `*risp*`
  con `switch-to-buffer` disferebbe ciò che l'espressione voleva.

=== `shell` <mod-shell>

`M-!` esegue un comando e mostra ciò che stampa in una striscia; `C-c !`
esegue la regione. L'esecuzione è `shell-command-start` (@comandi-shell); il
modulo è il modo del buffer d'uscita, i suoi tasti e colori, e i comandi.

+ *Un buffer per comando.* Due comandi nello stesso buffer mescolerebbero le
  loro righe. `shell-command` prende un BUFFER, come `compile`: senza, chiede
  prima a `shell-command-run-functions` (@agganci-tab).
+ *Una striscia, non mezzo schermo.* L'uscita si guarda di sfuggita mentre si
  lavora. La striscia è una, riusata finché mostra un'uscita; il focus resta
  dove si è premuto `M-!`.
+ *La riga d'uscita ha una forma fissa.* Così si colora secondo il numero, e un
  fallimento si vede senza leggere.

=== `show-paren` <mod-show-paren>

`show-paren-mode`: un modo minore (@modi-minori) senza etichetta, senza tasti
e senza hook. Il modulo lo fa con `define-minor-mode` e lo accende in ogni
buffer con `global-show-paren-mode`, un modo globale acceso alla definizione
(@modi-minori). La coppia
la cerca e la disegna `snapshot`, nella finestra con il focus, se il buffer ha
il modo acceso (@evidenziazioni).

+ *Il modulo è solo l'interruttore.* La coppia si calcola nella fotografia,
  sotto i suoi lock, dove Lisp non si può chiamare: il modo minore dice
  soltanto in quali buffer farlo.
+ *Senza etichetta.* Acceso ovunque, nella riga di stato sarebbe una parola
  in più in ogni finestra. `C-h M` lo elenca lo stesso.

=== `subword` <mod-subword>

Fa `subword-mode` con l'etichetta `Subword`, spento in partenza, e definisce
`subword-separators` con `defvar`, così un valore scelto prima del caricamento
resta. La stringa è globale, con un override tramite `buffer-put` nel singolo
buffer. Non sostituisce i tasti: le primitive di movimento e kill interrogano
il modo sotto il lock del buffer e condividono i calcoli di
`primitives/subword.rs` (@movimento). Così anche i prefissi e le chiamate Lisp
usano gli stessi confini. Il modulo non impone una regola di accensione:
movimento per sottoparole e separatori sono scelte per il buffer o per un
modo maggiore tramite le regole comuni dei modi minori.

=== `tables` <mod-tables>

Tabelle di testo come quelle di Org, in qualunque buffer. `table-align`
(`C-c |`) allinea la tabella su cui sta il punto; `table-mode` è un modo
minore (@modi-minori) che dà i tasti di Org attraverso un secondo modo minore,
`table-cell-mode`, acceso solo sulle righe di una tabella. Ogni comando passa
per `tables--update`: legge le righe della tabella in un modello --- i
separatori e le righe, ciascuna una lista di celle, e il posto del punto come
riga, cella e caratteri non bianchi prima di lui ---, lascia che il comando lo
cambi (una riga aggiunta, il punto spostato), calcola le larghezze, ridisegna
e scrive solo le righe che cambiano.

+ *I tasti solo dentro le tabelle.* Un modo minore che legasse Tab e Invio li
  toglierebbe in tutto il buffer; un comando di tabella che, fuori, chiamasse
  ciò che il tasto farebbe altrimenti lascerebbe `this-command` al proprio
  nome, e dopo `newline` `post-self-insert-hook` non girerebbe, né
  l'indentazione né il riempimento. `table-cell-mode` si accende e si spegne
  nel `post-command-hook` di `table-mode`: fuori da una tabella i tasti si
  trovano dove stanno sempre. È il binding condizionale di `orgtbl-mode`
  (il `:filter` di Emacs), fatto con i modi minori che l'editor ha.
+ *Il testo è l'unico stato.* Ogni comando rilegge la tabella: niente
  rappresentazione tenuta fra un comando e l'altro. Una copia dovrebbe sapere
  di undo, macro, `auto-revert` e testo inserito sopra la tabella, e una copia
  sbagliata riscriverebbe il testo dell'utente da dati vecchi. Ai tempi
  misurati non serve: in release pochi millisecondi per una tabella comune,
  meno di quaranta per sessanta righe lunghe tenute in ottanta colonne.
+ *Una tabella che va a capo diventa grid.* In una tabella di Org ogni riga
  di testo è una riga; con le celle su più righe serve un segno di dove una
  riga finisce, o il riallineamento dopo non distinguerebbe una riga andata a
  capo da due. Il segno è il bordo di `+` di pandoc e di `table.el`, che dice
  anche come leggere la tabella: in una grid le righe fra due bordi sono una.
  I separatori di Org diventano bordi di `=` e tornano separatori con
  `table-to-org`: andata e ritorno non perdono i gruppi di righe.
+ *Le larghezze: minimi, proporzione, ritaglio.* Il minimo di una colonna è
  la sua parola più larga, o la larghezza a cui le sue celle tengono in media
  `table-wrap-min-words` parole per riga, trovata dimezzando (una cella più
  larga non prende più righe). Lo spazio che resta va alle colonne in
  proporzione al testo che hanno oltre la loro larghezza; poi ognuna torna
  alla più stretta che non allunga nessuna riga, e ciò che libera va alle
  altre. Dare lo spazio una colonna alla volta, a quella che risparmia più
  righe, dava tabelle appena migliori, ma rifaceva in Lisp i totali di tutte
  le righe a ogni passo: due secondi per sessanta righe in debug.
+ *Le misure in Rust, la tabella in Lisp.* `string-width`, `string-pad` e
  `string-fill` (@righe, @riempimento) fanno in una chiamata i cicli più
  fitti, con la misura dello schermo; `string-join` di risp fa una riga in
  una volta. Sono primitive generali, e nessuna sa che cosa sia una tabella:
  il modulo resta quello che un utente legge e cambia.
+ *Il punto si ritrova contando i caratteri non bianchi.* Riallineare e
  andare a capo cambiano gli spazi, non il resto: il punto torna dopo lo
  stesso numero di caratteri non bianchi della sua cella, e dopo gli spazi
  se ne aveva uno davanti.

=== `tabs` <mod-tabs>

I comandi delle tab (@le-tab) e i loro tasti, `C-x t`, `C-<tab>` e
`C-S-<tab>`, come in Emacs. Il nucleo fa, sceglie, rinomina, sposta e chiude
una tab, e disegna la barra; il modulo aggiunge `tab-next` e
`tab-previous`, che girano intorno agli estremi, `tab-close-other`,
`tab-switch`, che sceglie per nome dalla più recente, e
`switch-to-buffer-other-tab`, `find-file-other-tab` e `dired-other-tab`,
che fanno in una tab nuova ciò che i loro tasti senza `t` fanno nella
finestra. Gli agganci per i moduli sono altrove (@agganci-tab).

+ *Un nome che non c'è fa una tab.* Come `C-x b` con un buffer: `tab-switch`
  scrive un nome e lo trova o lo fa, senza un secondo comando.
+ *La tab nuova solo se `tab-new` riesce.* Con un prompt aperto la tab non
  cambia (@decisioni-tab); aprire il file nella tab di prima la
  confonderebbe con quella che si voleva.
+ *`C-x t b` offre ciò che offre `C-x b`.* La stessa `listed-buffer-names`,
  e con `C-u` tutti: due comandi che scelgono un buffer non devono offrirne di
  diversi.
+ *I tasti di Emacs.* `C-x t` è libero, e chi viene da Emacs lo conosce; in
  Vim, quelli di Vim (@mod-vim).

=== `term` <mod-term>

`M-x term` apre un terminale (@term-editor) con la shell predefinita, o con
`C-u` una delle shell installate di `term-shells`, e gli dà una funzione per
gli eventi; il modulo dà a `term-mode` i suoi tasti e fa il modo copia, con
`C-c C-p` e `C-c C-n` da un prompt all'altro e Invio sul collegamento. È
tutto in Lisp, sopra le primitive del terminale, e si carica all'avvio, non
alla prima chiamata: senza, in un terminale ogni tasto, `C-x` e `M-x`
compresi, andrebbe al programma. Che cosa vede chi lo usa lo dice la pagina
`term`.

+ *Un'eccezione è un prefisso.* Il ripiego di `term-mode` prende ogni tasto
  che la sua keymap non lega né comincia (@keymap). Per ogni tasto di
  `term-keymap-exceptions` il modulo lega in `term-mode` la sequenza del tasto
  e di `<f35>`, che nessuna tastiera manda: il tasto diventa un prefisso, e le
  sequenze che comincia si cercano nelle mappe sotto, la globale com'è in quel
  momento. Costo: un legame finto per eccezione, che `C-h b` mostra.
  Scartato: copiare in `term-mode` i legami globali di `C-x`, che
  nasconderebbero quelli cambiati dopo; un comando su `C-x` che legga da sé il
  resto della sequenza, fuori dalla risoluzione dei tasti.
+ *`C-q` sotto una mappa transitoria che rifiuta.* `read-key-sequence`
  aspetta il resto di un prefisso, e `C-x` lo è. Sotto una mappa transitoria
  che rifiuta ciò che non lega, nessun tasto comincia una sequenza: `C-x`
  arriva da solo, e va al programma. Costo: `C-q-` nell'area dell'eco mentre
  si aspetta.
+ *Il buffer si ritrova dal terminale.* Il titolo rinomina il buffer, ma la
  funzione degli eventi riceve il nome del terminale: il buffer lo porta tra
  i suoi dati Lisp, sotto `term--name`, e si cerca tra i buffer. Costo: una
  scansione dei buffer per evento, e gli eventi sono pochi. Scartato: un nome
  fisso per il buffer, che con più terminali non dice quale è quale.
+ *OSC 51 non valuta.* La chiamata si legge come dati, e gli argomenti
  restano quelli scritti: un programma sceglie al più una funzione di
  `term-eval-functions` e le dà stringhe e numeri. Il nome della funzione può
  essere tra virgolette, come lo scrivono le funzioni di shell di vterm. Da
  un terminale aperto in una directory remota la chiamata si rifiuta.
  Scartato: valutare la forma, che darebbe al programma tutto il Lisp.
+ *Gli appunti si leggono solo chiedendo.* Per la stessa ragione di
  `clipboard` (@mod-clipboard): chiunque scriva sul terminale potrebbe
  leggerli. `term-clipboard` sceglie tra scrivere, chiedere ogni volta,
  anche per leggere, e niente; a un sì il programma riceve l'ultima
  uccisione, perché l'editor non legge gli appunti di sistema. Costo: la
  risposta si chiude con ST anche a una domanda chiusa da BEL. Scartato:
  leggere senza chiedere, anche come scelta.
+ *Prompt e collegamenti dai dati della copia.* `term-copy` lascia nel
  buffer le posizioni dei prompt e i collegamenti (@term-disegno); il
  modulo ci cammina sopra. Un collegamento `file://` si apre con
  `find-file`, gli altri con il programma del sistema (`xdg-open`, `open`,
  `explorer.exe`). Costo: l'URI di un file non si decodifica dai `%`.
  Scartato: overlay per i collegamenti, che non portano l'URI.
+ *Il rilevamento delle shell in comune.* `term-installed-shells` tiene le
  shell di una lista il cui programma sta nel `PATH` della macchina, secondo
  `host-executables`; `C-u M-x eshell` offre così le sue, e `eshell`
  richiede `term`. `term-shells` resta separata da `eshell-shells`: in un
  terminale una shell non ha bisogno degli accorgimenti con cui eshell la fa
  girare su una pipe. Costo: senza risposta dalla macchina si offrono tutte.

=== `text-scale` <mod-text-scale>

I comandi di Emacs sulla scala del testo del buffer corrente (@zoom):
`text-scale-increase`, `text-scale-decrease`, `text-scale-set` e
`text-scale-adjust`, su `C-x C-+`, `C-x C-=`, `C-x C--` e `C-x C-0`, con
l'offerta di `+`, `=`, `-` e `0` dopo ciascuno. Ctrl con la rotella non
passa di qui: esegue `mouse-wheel-text-scale`, una primitiva.

+ *Sopra due primitive.* `buffer-text-scale` e `set-buffer-text-scale` sono
  tutto ciò che il modulo sa; il resto è un numero di passi, e un passo fuori
  dai limiti lo tiene la primitiva, non il comando.
+ *Detto anche dove non si vede.* In un front-end senza la capacità
  l'offerta lo aggiunge al suo messaggio, e la riga di stato mostra i passi:
  un `C-x C-+` che non cambia nulla sullo schermo non sembra un tasto perso.

=== `theme` <mod-theme>

`C-c t` elenca i temi installati in `*Themes*`, e Return ne applica uno;
`select-theme` fa lo stesso da `init.lisp` (@facce).

+ *Un tema si applica in un modo solo.* La lista sceglie il nome e chiama
  `select-theme`.
+ *Un file di tema è dati.* Si legge quando il tema si applica, direttamente e
  non con `eval-file`, che cerca in `lisp-path`; elencare i temi legge solo le
  directory di `theme-path`.
+ *Ogni faccia si azzera prima.* Un tema sparso dopo uno completo non ne lascia
  nulla; il prezzo è che i temi non si compongono.
+ *L'elenco si legge dallo schermo*, come quelli di dired e dei buffer.

=== `vim` <mod-vim>

L'editing modale di Vim, in un modulo. `vim-mode` è un modo minore
(@modi-minori), senza etichetta: `M-x vim-mode` lo accende in un buffer,
`global-vim-mode` in ogni buffer adatto.

Uno stato --- Normal, Insert, Replace, Visual --- è una keymap locale
(`vim-normal-map`, `vim-insert-map`, `vim-replace-map`), consultata prima delle
keymap dei modi minori e di quella del modo; la keymap locale che il buffer
aveva si salva e si rende quando Vim si spegne. Accensione e spegnimento passano
dal `minor-mode-hook` del modo (`vim--toggled`): chiunque accenda il modo --- il
comando, `minor-mode-on`, una regola di `minor-mode-enable`, le regole di Vim
--- è lo hook a mettere lo stato Normal (`vim--setup`) o a toglierlo
(`vim--teardown`), e uno stato che c'è già resta. In Normal ogni tasto
stampabile è legato a `(vim--key TASTO)`, così nessun tasto scrive testo:
`vim--dispatch` interpreta il conteggio, l'operatore, il registro e il tasto
in attesa, che stanno in proprietà del buffer. Un movimento restituisce
`(POSIZIONE INCLUSIVA PER-RIGHE)`, e un operatore lo applica come intervallo; un
registro tiene la forma del testo: caratteri, righe o blocco.

Una sessione di Insert fa guardare alle porte le proprie modifiche
(`track-changes-begin` all'ingresso, `track-changes-end` all'uscita, @due-porte):
ciò che è cambiato, con l'azione che ha aperto la sessione, è ciò che `.` ripete.
Non copia il buffer: entrare e uscire costa quanto ciò che si è scritto, in un
file di due megabyte come in uno di una riga. Il cambiamento è cercato nel solo
tratto toccato, così una `a` scritta davanti a un'altra `a` è dove la si è
scritta, e `.` la scrive lì; i comandi della sessione si
uniscono in un passo di undo (`undo-join` nel `pre-command-hook` di `vim-mode`).
Replace fa lo stesso. I comandi `:` leggono la riga con `minibuffer-read`,
che la completa con Tab, e passano dai comandi dell'editor; la ricerca usa lo scanner di espressioni
regolari dell'editor, in offset di caratteri.

In Normal il cursore sta sul carattere dopo il punto: `vim--set-state` mette
la proprietà `show-paren-under-cursor` del buffer, che `show-paren-mode` legge
per accoppiare la parentesi sotto il cursore (@evidenziazioni); gli altri stati
la tolgono, e `vim--teardown` con loro. Solo Normal, non Visual: nella
selezione si accoppia come senza Vim, anche se la GUI disegna anche lì il
cursore a blocco.

+ *Un modo minore.* Elenco dei modi accesi, `minor-mode-p`, `C-h M`, hook che
  girano solo dove Vim è acceso (`pre-command-hook` e `post-command-hook` sono
  di `vim-mode`, non globali), e le regole dei ruoli di `MinorPolicies`
  (@ruoli): sono già dei modi minori, e Vim li prende così com'è. Il comando
  è quello di `define-minor-mode`; il suo corpo ricorda soltanto la scelta
  fatta a mano. Scartato: un modo minore che sia lo stato, cioè la sua keymap
  al posto di quella locale (vedi sotto).
+ *Uno stato è ancora una keymap locale.* Sintassi, indentazione, hook del modo
  e prompt restano del loro modo, sotto. La keymap locale sta sopra i modi
  minori: un modo minore acceso dopo Vim che lega un tasto vincerebbe su
  Normal, se lo stato fosse la keymap di `vim-mode`. Quella keymap resta per
  i tasti di ogni stato, sotto la keymap dello stato. Una keymap locale che
  un hook di modo installa mentre Vim è acceso si salva, e torna quando Vim si
  spegne.
+ *Il cambio di modo maggiore.* `change_major_mode` spegne i modi minori
  senza hook, e lo stato resta nelle proprietà del buffer:
  `vim--after-major-mode`, su `after-change-major-mode-hook`, riaccende il
  modo dove le regole lo vogliono, e lo hook ritrova lo stato com'era, una
  sessione di Insert compresa; dove non lo vogliono, `vim--teardown` toglie
  ciò che ne resta. Un `vim-mode` che il modo nuovo ha già acceso, con
  `minor-mode-enable` o da un suo hook, resta, salvo in un buffer spento a
  mano: la proprietà `vim-mode-asked` ricorda quel modo, e le regole lo
  contano finché il buffer lo tiene, anche in `vim-mode-refresh` e dopo
  `C-x C-w`.
+ *Condiviso e per buffer.* Registri, ricerche, `.` e macro sono dell'editor
  intero, come in Vim; lo stato modale è di ogni buffer.
+ *Quando accendersi.* `global-vim-mode`, `vim-mode-modes`, i modi esclusi ---
  le liste e i buffer dell'editor --- e `vim-mode-predicate` decidono; una
  scelta fatta a mano in un buffer resta finché `vim-mode-auto` non la rende.
  Le regole si riapplicano quando cambia il modo maggiore o il file visitato.
  `global-vim-mode` non è di `define-globalized-minor-mode`: spento, lascia
  acceso ciò che si è acceso a mano e i modi di `vim-mode-modes`.
+ *Il ruolo come ambito.* L'accensione automatica vale solo dove il ruolo è
  `editing` o ne deriva; a mano vale dove `MinorPolicies` ammette `vim-mode`.
  Il modulo dà un permesso in `view`, e quindi in `document-view`; `prompt` e
  `completion`, e i loro derivati, non hanno regole e restano chiusi. Il
  controllo è quello di ogni modo minore, in `minor_mode_on`: il comando dice
  perché, e `set-minor-mode-policy` lo cambia.
+ *I comandi `:` passano dall'editor.* `:w` e `:q` sono `save-buffer` e
  `quit`, con le loro domande.
+ *Una tabella, non un `cond`.* `vim-ex-commands` tiene ogni comando come
  `(NOME PIÙ-CORTO ESEGUI ARGOMENTO)`: eseguire una riga e completarla
  cercano il nome nella stessa lista, così un comando non si può eseguire
  senza che Tab lo conosca, e `vim-define-ex` vi aggiunge quelli
  dell'utente. Un nome abbreviato si cerca nell'ordine della tabella, che è
  quello di Vim: `w` è `write`, e `wq` va scritto intero. Sostituzioni,
  intervalli e numeri di riga restano prima della tabella: non cominciano
  con un nome.
+ *Si completa solo la parte che si scrive.* L'ON-CHANGE del prompt
  (`vim--ex-complete`) risponde `(START CANDIDATI)` (@minibuffer): il nome
  del comando dall'inizio, l'argomento da dove comincia, e per un file dal
  suo ultimo separatore, così la striscia mostra `main.rs` e non la riga
  intera. I completatori (`vim-complete-file` e gli altri) rispondono nella
  stessa forma, relativa all'argomento, e un comando dell'utente li riusa. I
  file vengono da `file-name-completions`, la regola di `C-x C-f`; `:find`
  da `file-index`, come `C-x p f`.
+ *Moduli chiesti solo se ci sono.* `:h` usa `manpage`, `:find` la radice di
  `project` e le esclusioni di `dired`, quando sono caricati: Vim non li
  chiede con `require`, e senza di loro `:find` cerca sotto la directory di
  lavoro, senza `.git` e ciò che dice `.gitignore`. I nomi si leggono nel
  buffer da cui si è scritto `:` (`vim--origin-call`), non in quello del
  prompt.
+ *Le tab con le primitive.* `gt`, `gT` e i comandi `:tab` usano
  `tab-list`, `tab-select`, `tab-new` e `tab-close` del nucleo, non il
  modulo `tabs`, che si può togliere (@agganci-tab).
+ *Un file solo.* Una funzionalità, una pagina, una feature: divisa in più
  moduli darebbe feature che nessuno chiede da sole.

=== `whitespace` <mod-whitespace>

Due modi minori (@modi-minori) per gli spazi a fine riga. `whitespace-mode`, senza etichetta e acceso in ogni buffer come
`show-paren-mode` (@mod-show-paren), con `global-whitespace-mode`, li fa disegnare a `trailing_highlights`
(@evidenziazioni). `whitespace-cleanup-mode`, con l'etichetta `Clean` e
spento finché qualcuno non lo accende, registra `whitespace--cleanup` nel
suo `before-save-hook`. Quel callback chiama `delete-trailing-whitespace`
con `point-min` e `point-max`: una regione attiva non restringe la pulizia.
Il registro seleziona il callback solo quando il modo è acceso, e il
protocollo comune lo esegue prima di ogni snapshot manuale (@file-su-disco).
Togliere l'hook basta a togliere la pulizia; nessun ramo nativo la ripete.

+ *Due modi, non uno.* Vedere gli spazi e farli togliere da un salvataggio
  sono due scelte: in un file d'altri si vogliono vedere senza che salvare
  tocchi righe che non si sono modificate.
+ *La pulizia spenta in partenza, e con un'etichetta.* Cambia il testo senza
  che chi salva lo chieda in quel momento: va scelta, per un buffer o con una
  regola per un modo maggiore, e dove è accesa la riga di stato lo dice.

=== I modi dei linguaggi <mod-linguaggi>

`rust-mode`, `risp-mode`, `cc-mode` (C e C++), `python-mode`, `toml-mode`,
`bash-mode`, `cmake-mode`, `markdown-mode`, `json-mode`, `yaml-mode`, `zig-mode`
e `matlab-mode` dichiarano le estensioni, l'indentazione e i due lessici
(@lessici). La grammatica colora il testo. La tabella sintattica guida
l'indentazione e il movimento fra espressioni.
`rust-mode` è il modello che la pagina `writing-modes` indica da copiare.

+ *Due lessici, e una forma in tutti e due.* La grammatica dice come appare il
  testo; la tabella che cosa è, ed è ciò che `C-M-f`, l'indentazione ed
  electric-pair leggono. Una stringa grezza di Rust si dichiara in entrambi, o
  lo scanner la legge come stringhe con codice in mezzo.
+ *Senza lookahead.* Il motore non ha lookahead, lookbehind né backreference:
  una regola prende di più e colora un gruppo, e dove servirebbe `(?<!\\)` una
  regione nomina un escape. Il letterale di carattere di Rust è una regola, che
  comincia una colonna prima della stringa e vince; non una regione, che una
  lifetime aprirebbe fino alla fine del file. Le stringhe grezze di C++ con
  delimitatore si dichiarano una per una.
+ *Il vocabolario scritto una volta.* La lista sotto la proprietà `keywords`
  è ciò che `capf-mode-keywords` offre, e `regexp-opt` ne fa il modello che
  colora: due copie divergerebbero in silenzio, con una parola che si colora e
  non si completa.
+ *L'apice è un prefisso, in `risp-mode`.* `'`, #raw("`") e `,` hanno la
  classe `prefix` (@tabella-sintattica), così `backward-sexp` si ferma prima di
  loro e non dopo: il REPL trova i confini di un'espressione con quel
  movimento (@mod-risp-repl), e senza il prefisso valuterebbe `(1 2)` dove è
  scritto `'(1 2)`.
+ *risp-mode chiede il vocabolario.* Funzioni e macro vengono da
  `all-functions` e `all-macros`, al caricamento e con
  `risp-refresh-vocabulary`, non a ogni visita, che compilerebbe un modello su
  ogni nome per ogni file aperto. Si scrivono solo le forme speciali, che non
  hanno un legame da riportare. I confini sono scritti, non `\b`, perché un
  nome può finire con `+` o `<`.
+ *cmake-mode colora un comando solo davanti alla sua parentesi.* CMake legge
  i nomi dei comandi senza badare alle maiuscole e gli argomenti come parole
  qualunque: la regola ha `(?i)` e chiede la `(`, così `IF(` è una parola
  chiave e `set(if 1)` no. Le costanti e gli operatori delle condizioni, che
  CMake scrive in maiuscolo, si colorano solo così. Gli argomenti e i commenti
  tra parentesi quadre, `[=[ ... ]=]`, chiudono con lo stesso numero di `=`:
  senza backreference ogni lunghezza è una regione a sé, e se ne dichiarano
  tre, da zero a due `=`.
+ *L'indentazione di CMake va per comandi.* Un comando può stendere i suoi
  argomenti su più righe: la regola risale dalla riga di codice precedente,
  fuori da stringhe e parentesi, fino alla riga dove quel comando comincia, e
  legge il suo nome; un blocco si apre dopo `if`, `foreach`, `while`,
  `function`, `macro`, `block` e i rami `elseif` ed `else`, e i comandi che
  li chiudono tornano indietro di un livello. Dentro le parentesi vale
  `prog-indent--under`, come in Python e in TOML.

== Le decisioni <decisioni-moduli>

+ *Il modello di Emacs.* `require` e `provide`, con la lista `features`,
  sono ciò che chi scrive Lisp si aspetta, e risolvono i due problemi del
  caricamento con `eval-file`: un modulo caricato due volte, e l'ordine delle
  righe di `init.lisp` come unica descrizione delle dipendenze. Scartato: un
  elenco di dipendenze in Rust, o un'intestazione da leggere come quella di
  package.el, che direbbero la stessa cosa in un posto in più.
+ *Un modulo che non c'è è un nil, non un errore.* In Emacs `require` di un
  file che non trova segnala un errore. Qui risponde nil e lo scrive nel log,
  come faceva `eval-file`: l'`init.lisp` predefinito deve caricarsi in un
  editor senza moduli, quello dei test, e un modulo tolto non deve fermare
  l'avvio. Un modulo che c'è e fallisce, invece, è un errore, che ferma
  `init.lisp` ma non l'editor (@decisioni-avvio).
+ *Il `provide` in fondo.* Una feature è caricata quando il suo file è finito;
  messo in cima, un `require` dello stesso modulo durante il caricamento lo
  troverebbe già caricato a metà. Il `require` in cima dice al lettore che
  cosa il modulo usa, prima di leggerlo; può stare anche in mezzo, dove serve.
+ *Ciò che un `require` fallito ha caricato se ne va.* Come in Emacs: un
  modulo fermato a metà non è in vigore, e nemmeno ciò che ha caricato per
  strada, che un secondo `require` caricherebbe di nuovo. I fallimenti restano
  registrati: `feature-status` dice `failed`, e il prossimo `require` riprova.
+ *Il descrittore di un plugin si legge, non si esegue.* Sapere che cos'è un
  plugin non deve far girare il suo codice: un gestore di pacchetti potrà
  elencare, controllare e togliere senza caricare nulla.
+ *I plugin si cercano all'avvio.* La cartella dei dati si legge una volta,
  prima di `init.lisp`, che può così chiedere un plugin per nome. Un plugin
  aggiunto mentre l'editor gira si trova al prossimo avvio.

Le variabili che l'editor legge da Lisp:

#ref-table(
  columns: (4.6cm, 2.2cm, 1fr),
  header: ([Variabile], [Default], [Effetto]),
  [`echo-message-timeout`], [5], [Secondi di permanenza di un messaggio; `nil` per sempre.],
  [`max-echo-area-height`], [0,25], [Fin dove cresce l'area messaggi per un messaggio di più linee: sotto 1 una parte del frame, da 1 righe (@area-messaggi).],
  [`mode-line-format`], [vedi sopra], [Riga di stato.],
  [`window-separator`], [`"│"`], [Carattere tra finestre; `nil` per uno spazio.],
  [`display-line-numbers-type`], [`t`], [I numeri di `display-line-numbers-mode`: `'relative` per la distanza dal punto, ogni altro valore per il numero della riga (@margine).],
  [`display-line-numbers-width`], [3], [Cifre minime del margine.],
  [`mouse-mode`], [`nil` (`t` in `init.lisp`)], [Il mouse all'editor invece che al terminale.],
  [`frame-width`, `frame-height`], [---], [Dimensioni correnti, scritte dal front-end.],
  [`lisp-path`], [vedi @percorsi-moduli], [Dove `require` ed `eval-file` cercano i moduli.],
  [`theme-path`], [vedi @percorsi-moduli], [Dove si cercano i temi.],
  [`help-key`], [`"C-h"`], [Il tasto che, dopo un prefisso, chiede che cosa lo segue.],
  [`prefix-hint-function`, `prefix-hint-delay`], [`nil` (`which-key-hint` in `init.lisp`), 1], [Chi dice che cosa mostrare di una sequenza a metà, e dopo quanti secondi (@suggerimento-prefisso).],
  [`worker-fuel`], [200.000], [Passi per turno di un worker.],
  [`watch-file-interval`], [3], [I secondi tra un controllo dei file e il seguente (@mod-auto-revert).],
  [`auto-save`, `auto-save-interval`, `auto-save-directory`], [`t`, 30, cache/autosave], [L'autosalvataggio.],
  [`history-length`], [100], [Voci per storia di prompt.],
  [`save-history`, `recent-files-length`, `save-place`], [`t`, 50, `t`], [Che cosa la sessione tiene da un avvio all'altro (@memoria).],
  [`session-save-interval`], [60], [Ogni quanti secondi la sessione si scrive mentre l'editor gira; `nil` solo all'uscita (@memoria).],
  [`highlight-all-matches`], [`t`], [Le corrispondenze di una ricerca, disegnate tutte (@evidenziazioni).],
  [`isearch-lazy-count`], [`t`], [Il conteggio `3/17` nel prompt di una ricerca (@conteggio).],
  [`delete-trailing-lines`], [`t`], [Le righe vuote in fondo al buffer, tolte con gli spazi a fine riga (@verbi).],
  [`fill-column`], [70], [La colonna di `M-q` e di `auto-fill-mode`; anche come proprietà di un modo e nei dati di un buffer (@riempimento).],
  [`*minibuffer-read-function*`], [`default-minibuffer-prompt`], [Chi apre i prompt.],
  [`*key-capture-function*`], [`nil`], [Chi riceve la prossima sequenza invece di eseguirla.],
)

// ===========================================================================
= I test <test>
// ===========================================================================

I test dell'editor stanno in `core/src/tests/`, uno o più file per
funzionalità (circa cento), più `tests/perf/` per le misure; quelli del
front-end in `src/tests/` e, per la finestra grafica, in `src/gui/tests.rs`.
Costruiscono un editor con `create_global_env`, caricano i moduli Lisp che
servono con `include_str!` e valutano Lisp o simulano tasti con
`handle_key_event`. `isolate_config_for_tests` punta `RSEDIT_CONFIG_DIR` a una
directory temporanea del processo, una volta sola, così i test non scrivono
nella configurazione di chi li esegue. Ogni file comincia con ciò che prova e
con il rimando `Design:` alla parte del manuale che lo spiega.

Alcuni file meritano di essere conosciuti prima di cambiare il codice che
proteggono: `layering_tests` (i confini e la mappa di `lib.rs`),
`host_boundary_tests` (il disco e i processi solo da `host/`),
`deadlock_tests` (i lock attraverso Lisp), `primitive_shape_tests` (le forme
condivise dalle primitive), `edit_protection_tests` (sola lettura),
`undo_tests`, `frame_snapshot_tests`. `perf::editor_performance_suite` misura
tempi reali ed è esclusa dalla suite ordinaria: si esegue da sola, come dice
`PERFORMANCE.md`.

== I test della documentazione <test-documentazione>

Una parte dei test controlla ciò che l'editor dice di sé contro l'editor che
gira: `guide_tests` le pagine del manuale utente, `doc_faithfulness_tests` le
docstring e i legami, `doc_pointer_tests` i rimandi dal codice a questo
manuale, le intestazioni dei moduli Lisp e che nessuno rimandi più a un
progetto passato nel manuale, `shipped_lisp_tests` i moduli
distribuiti. `shipped.rs` dice a tutti che cosa è distribuito, letto da dove è
definito: i moduli che l'`init.lisp` predefinito carica, le pagine di `man/`,
i nomi che l'editor aggiunge al suo Lisp. L'unica eccezione è
`doc_exceptions/quoted_elsewhere.txt`: i nomi che le pagine e le docstring
citano come #raw("`nome'") senza che siano dell'editor, come le forme speciali
del Lisp; un nome che nessuno cita più fa fallire il test.

+ *Una pagina che sbaglia è peggio di nessuna.* Chi preme un tasto che la
  pagina promette e riceve «undefined» smette di credere anche alle parti
  vere; e nulla impedisce da sé che succeda, perché un tasto spostato o un
  comando rinominato non fanno pensare alla prosa di un'altra directory.
  `guide_tests` risolve ogni riga delle sezioni KEYS come l'editor risolve i
  tasti, e controlla le pagine nominate da SEE ALSO, l'indice della guida, i
  moduli di `rsedit` e i nomi delle SYNOPSIS.
+ *La prosa non si controlla.* Un tasto citato in una frase non si verifica:
  per questo i tasti che una pagina insegna stanno anche nella sua sezione
  KEYS, dove un test li legge. È un limite vero, la parte della deriva che si
  prende a buon mercato.
+ *Le affermazioni che possono essere false.* `doc_faithfulness_tests`
  controlla che una primitiva cominci la sua documentazione con la propria
  chiamata, che ogni comando e ogni funzione dei moduli abbiano una docstring,
  che ogni nome registrato come comando abbia una funzione, che ogni tasto sia
  legato a qualcosa che esiste, che ogni variabile dei moduli sia documentata
  e che i nomi citati fra un apice inverso e un apostrofo esistano. Gli esempi e lo stile no: un esempio non
  può essere sbagliato come una firma che nomina un'altra funzione, e un test
  con un'opinione sullo stile verrebbe aggirato.
+ *Un elenco solo.* I test prendono da `shipped.rs` ciò che è distribuito,
  invece di tenerne elenchi propri, che si allontanano dal vero.
+ *I moduli si caricano come in `init.lisp`, ma con gli errori.* Nell'editor
  `require` scrive nel log un modulo che non trova, perché un modulo mancante
  non fermi l'avvio; il silenzio è il prezzo, e `shipped_lisp_tests` carica i
  moduli nello stesso ordine pretendendo gli errori.
+ *Ogni rimando porta a un'etichetta.* Un'etichetta rinominata lascia un
  rimando che non porta da nessuna parte, e solo un test se ne accorge:
  `doc_pointer_tests` legge il codice, i test e i moduli Lisp.

// ===========================================================================
= Ricette <ricette>
// ===========================================================================

== Una primitiva o un comando in Rust

+ Scegli il modulo di `primitives/`; scrivi la docstring come `const`, con la
  firma nella prima riga.
+ Scrivi la funzione con `primitive!`. Leggi lo stato con le closure della
  facciata (`with_current_buffer_mut`, `windows`, …) e #emph[non] chiamare Lisp
  con un lock preso: copia, rilascia, poi chiama.
+ Modifica il testo solo con `insert_text` e `delete_range`, e controlla il
  loro risultato.
+ Se scorri qualcosa di grande, addebita il carburante (`ctx.consume_fuel`).
+ Registra con `into.function` o, per un comando, con `into.command` e le
  specifiche degli argomenti.
+ Aggiungi i test in `core/src/tests/` e aggiorna la tabella di @primitive.

== Un comando in Lisp

```lisp
(defcommand count-words-region (start end) ("r")
  "Report how many words the region holds."
  (message "%d words" (length (split-string (buffer-substring start end)))))
(define-key nil "M-=" 'count-words-region)
```

`define-key` con `nil` lega nella keymap globale, con un simbolo di modo nella
keymap di quel modo. Un comando legato senza argomenti passa da
`call-interactively`, che gli chiede la regione.

== Un modo maggiore

Il modello è `rust-mode.lisp`:

```lisp
(make-mode 'toy-mode)
(add-syntax-region 'toy-mode "\"" "\"" 'string "\\\\.")
(add-syntax-rule 'toy-mode "#.*" 'comment)
(add-syntax-rule 'toy-mode "\\b(let|if|else)\\b" 'keyword)
(set-comment-syntax 'toy-mode '(("#")))
(put 'toy-mode 'tab-width 2)
(add-auto-mode "\\.toy$" 'toy-mode)
```

Le regioni prima delle regole; ciò che può attraversare una riga è una regione,
il resto una regola. Ricorda che `make-mode` sostituisce un modo esistente.

== Un lavoro di sfondo

In Lisp: `background-call` con una fiber che fa `(yield)` tra un pezzo e
l'altro e una callback `ON-DONE` per il risultato, oppure `define-worker` con
una fiber che aspetta il suo argomento, `(yield '(wait TOPIC))`. La pagina
`background` ha gli esempi, e le regole che un lavoro segue sono in
@lavori-lisp.

In Rust:

+ Scrivi un tipo che implementa `Job<EditorState<B>>`. Ogni `step` fa una
  quantità limitata di lavoro: copia sotto lock, lavora senza, ricontrolla la
  versione prima di salvare. Dichiara le unità con `cx.worked`, e risponde
  `Continue` se resta altro, `Wait` o `Sleep` se no. Il modello è
  `Highlighter` (@utenti-sfondo).
+ Dagli una `Spec`: un nome unico, la classe (`High` solo se l'utente aspetta
  di vederne il risultato), l'unità, gli argomenti che lo svegliano, e
  `Start::After` se il primo passo non serve subito.
+ Sottomettilo con `work().submit(spec, Box::new(lavoro))` dove lo stato
  esiste: in `EditorState::new`, o in `create_global_env` se legge
  impostazioni del Lisp, che allora rilegge a ogni passo.
+ Ciò che può bloccarsi non è un lavoro: va su un thread dedicato, con
  `spawn_work`, o con `spawn_writer` se scrive in un buffer, e con
  `Stop::on_cancel` per l'azione che lo sblocca.
+ Aggiungi la riga alla tabella di @utenti-sfondo, e i test in modalità
  manuale (@prove-sfondo).

== Un modulo Lisp nuovo

Scrivi `core/lisp/<genere>/nome.lisp` come dice @scrivere-moduli:
l'intestazione con la pagina e il rimando a una sottosezione nuova di
@moduli-distribuiti, i `require` di ciò che usa in cima e `(provide 'nome)` in
fondo. Aggiungi una dichiarazione `(use-package nome)` a
`core/lisp/features/default-configuration.lisp` e la riga del modulo nella
sezione MODULES della pagina `rsedit`, nello stesso ordine. Aggiungi un test
che lo carichi. `build.rs` lo copia da solo.

== Un nuovo front-end

Un front-end deve: dichiarare con `set_capabilities` ciò che sa disegnare,
prima della prima fotografia (@capacita); tradurre gli eventi nei tipi di
`rsedit_core`; chiamare `handle_key_event`, `handle_paste`,
`handle_mouse_event` e `resize`; comunicare `frame-width` e `frame-height`; in un ciclo, chiedere `snapshot` e disegnarlo
senza tenere nulla dell'editor; aspettare al massimo `next_redraw_in` (e
`drag_scroll_in`) e chiamare `tick` quando l'attesa scade; farsi svegliare da
`on_background_change` quando un lavoro di sfondo cambia qualcosa; mettere
`frame.clipboard` negli appunti. Tutto ciò che c'è da sapere su colori, bordi e
cursore è nella fotografia; `src/tui/` è l'esempio completo (@ciclo-tui).
`src/server/` è il terzo, senza schermo: lo stesso ciclo, con gli eventi che
arrivano da un socket e le fotografie che vi partono (@remoto-schermo). Un
front-end in un altro processo non ha l'editor: si attacca a una sessione con
i tipi di `screen/` --- `FromClient`, `FromServer` ---, chiede i menu con
`Request` e trova in `FrontEndState` ciò che gli altri leggono dall'editor.
`src/tui/` e `src/gui/` chiedono tutto ciò a un `Backend` (`src/backend.rs`),
non a `EditorState`: lo stesso ciclo disegna l'editor del processo (`Local`) o
una sessione (`Remote`, `src/client/`). Un front-end nuovo che fa lo stesso
sa disegnare anche le sessioni; realizzando `FrontEnd`, si avvia con
`start`, che dichiara, dà la prima dimensione e registra la callback
nell'ordine giusto (@front-end).

// ===========================================================================
= Appendice
// ===========================================================================

== Glossario

/ Buffer: testo con punto, mark, storia e modo; può visitare un file.
/ Punto: la posizione del cursore in un buffer, in caratteri.
/ Mark, regione: una seconda posizione; la regione è tra mark attivo e punto.
/ Comando: una funzione registrata con le sue specifiche di argomenti.
/ Keymap transitoria: una keymap consultata prima di tutte, finché non viene tolta.
/ Compartimento: un gruppo di campi dello stato sotto un solo lock, in `managers/`.
/ Facciata: `EditorState`, l'unico che tiene più lock di compartimento insieme.
/ Fotografia: il `FrameSnapshot`, ciò che il front-end disegna.
/ Lavoro: ciò che il WorkManager esegue a passi; implementa `Job`. Nel codice è un #emph[job]\; #emph[work] è un lavoro o un thread dedicato, e #emph[worker] resta solo nei nomi del Lisp (`define-worker`, `stop-worker`, `running-workers`, `worker-fuel`).
/ Passo: una chiamata a `Job::step`, cioè una quantità limitata di lavoro.
/ Argomento: un evento con un nome e senza dati, cioè un contatore che cresce a ogni emissione.
/ Esecutore: il thread del WorkManager che esegue i passi, uno alla volta.
/ Thread dedicato: un thread del WorkManager per un lavoro che può bloccarsi, fermato con il suo `Stop`.
/ Watchdog: il thread del WorkManager che osserva il passo in corso e scrive il file di log.
/ Callback dovuta: una chiamata chiesta da un lavoro di sfondo ed eseguita dal thread dei comandi.
/ Epoca: il timbro del comando corrente, con cui l'undo raggruppa le modifiche.
/ Porta: uno dei due punti da cui passa ogni modifica di un buffer, che la registra nell'undo e sposta mark, overlay e testo virtuale (@due-porte).
/ Keymap locale: la keymap di un buffer, consultata prima di quella del suo modo e di quella globale; vim vi mette i suoi stati.
/ Finestra flottante: una finestra disegnata sopra quelle affiancate, in un rettangolo suo: un prompt, il `*Backtrace*`.
/ Striscia: una finestra bassa in fondo al frame che mostra un buffer di servizio, l'uscita di un comando o i candidati di un completamento.
/ Lessico: uno dei due modi in cui un modo legge il testo: la grammatica, che colora, e la tabella sintattica, che dice che cosa il testo è (@lessici).
/ Modulo: un file Lisp di `core/lisp/` che fornisce una feature con `provide` e si carica con `require`.
/ Feature: il nome con cui un modulo si fornisce e si chiede; `features` elenca quelle caricate.
/ Plugin: una cartella di moduli scritti da altri, nella directory dei dati, con un descrittore letto come dati (@plugin).
/ Front-end: il programma che legge gli eventi e disegna la fotografia: la TUI o la finestra grafica; o il server delle sessioni, che passa gli uni e l'altra ai suoi client.

== Mantenere aggiornato questo manuale

Le regole sono in `documentazione.typ`: dove sta ogni informazione, come si
scrivono il rustdoc, i commenti e questo manuale, che cosa controllano i test.
Quando il codice cambia:

- Nuovo campo di `EditorState` o nuovo compartimento → @stato (tabelle e ordine
  dei lock).
- Cambiamento del percorso di un tasto → @tasto; di `call-interactively` →
  @comandi.
- Nuova primitiva o nuovo modulo di `primitives/` → @primitive, la tabella dei
  moduli e il totale.
- Nuovo lavoro dell'editor → la tabella di @utenti-sfondo; nuova opzione o
  nuova segnalazione → @misure.
- Nuovo campo della fotografia o cambiamento di un front-end → @frame,
  @ciclo-tui o @gui.
- Nuovo modulo Lisp → una sottosezione di @moduli-distribuiti, con
  l'etichetta a cui rimanda la sua intestazione; nuova variabile letta da Rust
  → la tabella di @moduli-lisp.
- Nuovo file sorgente → la sua documentazione rimanda alla sezione che lo
  spiega; nuova sezione → un'etichetta, che poi non cambia.
- Difetto corretto → aggiorna la descrizione e togli il rimando al rapporto;
  la scheda passa tra le risolte.

Gli estratti di codice vanno riletti quando cambia la funzione da cui vengono.
I diagrammi usano gli aiuti di `style.typ`. `doc_pointer_tests` controlla che
ogni rimando dal codice porti a un'etichetta del manuale, che ogni rimando al
rapporto nomini una scheda aperta e che ogni estratto venga da un file che
esiste. Dopo ogni modifica si compila il PDF, si guardano le pagine toccate e
lo si mette nello stesso commit del sorgente.
