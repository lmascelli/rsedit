#import "style.typ": *

#show: preamble.with(
  title: "Il terminale",
  subtitle: [Un emulatore di terminale fedele e veloce, su Linux, macOS e Windows --- progetto],
)

#set text(lang: "it")

// Nelle celle strette il testo giustificato apre spazi enormi tra le parole.
#show table: set par(justify: false)
// Un blocco di codice non si spezza tra due pagine.
#show raw.where(block: true): it => block(breakable: false, it)

// Un rimando al manuale per sviluppatori, per etichetta.
#let manuale(etichetta) = text(size: 0.9em, fill: dim)[(manuale, #raw("<" + etichetta + ">"))]

#outline(depth: 2, indent: auto)

// ===========================================================================
= In breve <in-breve>
// ===========================================================================

Questo è il progetto di una funzione che non c'è ancora: un emulatore di
terminale dentro rsedit, in cui una shell, vim, less, htop o ssh girano come in
un terminale vero. Deve essere fedele, con xterm come riferimento, e veloce: un
`cat` di un file grande non ferma l'editor, e l'eco di un tasto arriva sullo
schermo entro un frame. Deve funzionare su Linux, macOS e Windows, e anche su
un'altra macchina, attraverso l'agente del lavoro remoto. Come vuole
`documentazione.typ` per ciò che non è ancora scritto, il documento dice i
mattoni che usa e ciò che manca al nucleo; quando il codice ci sarà, ciò che
resta valido passerà nel manuale e il progetto si toglierà.

Il meccanismo sta in Rust: lo pseudoterminale (pty), la lettura delle sequenze,
la griglia delle celle, la semantica di xterm, le risposte che il programma
aspetta subito e la codifica dei tasti. Le regole stanno in risp: il modo
`term-mode`, quali tasti vanno al programma, la configurazione, e che cosa fare
del titolo, della directory, degli appunti e delle sequenze che il nucleo non
conosce (@confine). Il terminale convive con eshell, che resta la shell a righe
dell'editor, e quattro ponti li legano (@eshell).

// ===========================================================================
= I mattoni che ci sono <mattoni>
// ===========================================================================

Il nucleo ha molti dei pezzi che servono, ma non un pty: oggi ogni processo
parla con l'editor attraverso pipe.

#ref-table(
  columns: (5.4cm, 1fr),
  header: ([Mattone], [Che cosa dà al terminale]),
  [I processi dialoganti #manuale("processi-dialoganti")], [Tre thread per processo; l'output consegnato da `tick`, al più 64 consegne o 10 ms per passata (`PASS_DELIVERIES`, `PASS_TIME`); una coda di 256 voci o 4 MiB (`QUEUE_ENTRIES`, `QUEUE_BYTES`) che, piena, fa aspettare il programma e non l'editor. Il terminale non passa da questa coda: il parsing si fa nel thread che legge (@thread).],
  [L'avvio dei processi #manuale("processi-figli")], [`Spec`, `Leads` e `spawn` in `host/local.rs`; `Process`, `reap`, `stop_process` e `signal` in `host/process.rs`, con `setsid` dichiarato a mano; ogni figlio ricordato da `remember_child_process` e fermato all'uscita da `kill_left_over`. Il pty è un altro modo di avviare uno `Spec`.],
  [Le callback dovute #manuale("callback-dovute")], [Un evento nato su un thread qualunque arriva a una funzione Lisp sul thread dei comandi, tra un comando e l'altro. Gli eventi del terminale passano di qui (@risposte-osc).],
  [La fotografia #manuale("frame")], [`FrameSnapshot`: righe di testo ed evidenziazioni, ognuna con una `Face` del registro, che cresce soltanto; `SCREEN_PROTOCOL` vale 1. In modalità server lo schermo ha la misura dell'ultimo client attivo.],
  [Facce e temi #manuale("facce")], [`Style` ha i colori di primo piano e di sfondo, `bold`, `italic`, `underline` e `reverse`; `Color` è solo RGB, e la TUI lo riduce a 256 o 16 colori #manuale("tui").],
  [Quando ridisegnare #manuale("utenti-sfondo")], [Un cambiamento che viene da fuori ridisegna al più ogni 40 ms (`TURN_INTERVAL`, `next_redraw_in`).],
  [Ruoli e modi minori #manuale("ruoli")], [Il ruolo di un buffer non cambia mai, e un ruolo senza genitore è una radice chiusa. `MinorPolicies::decide` permette o rifiuta un modo minore secondo il ruolo; `read-only-mode` lo decide il nucleo (`DecidedBy::Core`). vim-mode è permesso nel ruolo `view` #manuale("mod-vim").],
  [Le keymap #manuale("keymap")], [Un ripiego, `character_handler`, ma solo per i caratteri senza modificatori.],
  [I processi remoti #manuale("remoto-processi")], [L'agente sull'altra macchina avvia un processo (`Op::Spawn`), gli manda segnali (`Op::Signal`) e ne porta i byte su un canale.],
  [eshell #manuale("mod-eshell")], [La shell a righe dell'editor, su pipe; oggi toglie le sequenze dall'output. La decisione «Pipe, non pseudoterminale» #manuale("shell-senza-terminale") dice già che l'emulazione di un terminale «userà un pty quando ci sarà».],
  [Le dipendenze], [Nel `Cargo.lock` ci sono già `libc`, `windows-sys`, `memchr` e `arrayvec`; `unicode-width` è già una dipendenza di `rsedit_core`.],
)

Ciò che manca al nucleo:

- un pty su Unix e una ConPTY su Windows (@pty);
- un parser delle sequenze, una griglia e la semantica di xterm (@parser,
  @griglia, @semantica);
- nello schermo, gli attributi e i colori che un terminale usa, gli stili
  scritti nelle evidenziazioni e la forma del cursore (@schermo);
- un ruolo e una keymap in cui ogni tasto può andare al programma
  (@ruolo-tasti);
- un ridisegno più svelto dei 40 ms di oggi (@thread);
- i test dei processi su macOS e Windows: il workflow di rilascio esegue tutti
  i test su Linux, su macOS solo i gruppi del remoto e del server, su Windows
  nessuno (@test).

// ===========================================================================
= Il confine tra Rust e Lisp <confine>
// ===========================================================================

Un terminale riceve da pochi byte a decine di megabyte al secondo, e ogni byte
può cambiare il significato del seguente. Le misure di risp (build release,
`opt-level` 3) dicono dove il Lisp può stare:

#ref-table(
  columns: (1fr, 3.2cm),
  header: ([Che cosa], [Quanto]),
  [un giro di `while` vuoto], [circa 0,56 µs],
  [una chiamata di funzione], [circa 0,4 µs],
  [lo smistamento di una sequenza con un `cond` di 13 rami], [4,5--5 µs],
)

Byte per byte, in Lisp si resta sotto 1 MB/s; sequenza per sequenza, tra
200~000 e un milione al secondo, cioè da mezzo secondo a due secondi e mezzo
per un `git log --color` di 100~000 righe. risp è un interprete ad albero, con
gli ambienti in `HashMap` sotto `RwLock`, i numeri solo `f64`, niente
operazioni sui bit e vettori immutabili; il progetto non lo cambia.

#ref-table(
  columns: (2cm, 1fr),
  header: ([Dove], [Che cosa]),
  [Rust], [il pty (@pty); il parser (@parser); la griglia e lo scrollback (@griglia); la semantica di xterm (@semantica); le risposte che il programma aspetta nel flusso (@risposte-osc); la codifica di tasti, incolla, mouse e focus secondo i modi (@input)],
  [risp], [il modo e i tasti (@ruolo-tasti); la configurazione (@superficie); gli eventi fuori banda: titolo, directory, collegamenti, appunti, segni del prompt, campanello, chiamate da OSC 51; i gestori delle sequenze che il nucleo non gestisce],
)

Un gestore Lisp è chiamato solo per ciò che il nucleo non gestisce, e dopo: il
flusso non lo aspetta, e il gestore non può cambiare come si leggono i byte
seguenti.

// ===========================================================================
= Il parser <parser>
// ===========================================================================

Il parser, in `term/parser.rs`, è la macchina a stati di Paul Williams per i
terminali DEC, scritta a mano: gli stati ground, escape, CSI, OSC e DCS, e SOS,
PM e APC, che si leggono fino alla fine e si ignorano. Consegna le sue azioni a
un trait che la semantica implementa, e non sa nulla della griglia né
dell'editor.

- *I tratti stampabili interi.* Il testo tra due sequenze arriva alla
  semantica come una `&str`, non un carattere alla volta, e la larghezza dei
  caratteri si calcola nello stesso passaggio che li scrive nella griglia: è
  ciò che porta il testo semplice oltre i 100 MB/s (@prestazioni).
- *L'UTF-8 spezzato.* Una lettura può finire a metà di un carattere: i byte che
  restano aspettano la lettura seguente, come fa `incomplete_tail` per i
  processi. Un byte non valido diventa U+FFFD.
- *I sottoparametri.* Quelli separati da `:` fanno parte della sequenza, per i
  colori (`38:2::R:G:B`) e per gli stili della sottolineatura (`4:3`).
- *I limiti.* Il numero dei parametri e la lunghezza di un OSC o di un DCS
  hanno un limite: una sequenza che non finisce non fa crescere la memoria.
- *C1, CAN e SUB.* I C1 a 8 bit in UTF-8 non sono controlli, e si ignorano; CAN
  e SUB annullano la sequenza in corso.

`vte`, il parser di Alacritty, entra solo nei test, come termine di confronto
su byte casuali (@test).

// ===========================================================================
= La griglia <griglia>
// ===========================================================================

La verità del terminale sta in Rust, in `term/grid.rs`: lo schermo principale,
quello alternativo e lo scrollback. Il buffer dell'editor non ne tiene una
copia in testo.

- *Le celle.* Una cella occupa circa 8 byte: il carattere, l'indice del suo
  stile e tre bit, per un carattere largo, per la coda di un carattere largo e
  per l'a capo morbido alla fine della riga. Gli stili stanno in una tabella del
  terminale. I caratteri di larghezza zero, come gli accenti combinanti, si
  attaccano alla cella che li precede, fuori dagli 8 byte.
- *Lo scrollback.* Un anello di righe, 10~000 per default
  (`term-scrollback-lines`). Una riga non conserva gli spazi finali, e a 200
  colonne uno scrollback pieno resta sotto i 16 MB. Non si salva: muore con
  l'editor, e in modalità server vive nel server e sopravvive al client.
- *Le righe danneggiate.* Ogni riga sa se è cambiata dall'ultima fotografia, e
  la fotografia rilegge solo quelle (@thread).
- *Il reflow.* Quando la larghezza cambia, le righe unite da un a capo morbido
  si ricompongono alla larghezza nuova, come in kitty, WezTerm e Windows
  Terminal: lo schermo principale e lo scrollback, non lo schermo alternativo,
  che il programma ridisegna da sé. Su Windows solo lo scrollback, perché lo
  schermo visibile lo ridisegna ConPTY (@pty-windows).
- *La larghezza.* Per carattere, con `unicode-width` e la regola di
  `char_cells`: la griglia e lo schermo dell'editor contano le colonne allo
  stesso modo. Il modo 2027, la larghezza per grafema, viene dopo (@domande).

// ===========================================================================
= La semantica di xterm <semantica>
// ===========================================================================

Dove i terminali non sono d'accordo, si fa come xterm. Il terminale si presenta
con `TERM=xterm-256color` (`term-name`), `COLORTERM=truecolor` e
`TERM_PROGRAM=rsedit`. La semantica, in `term/terminal.rs`, esegue sulla
griglia le azioni del parser.

#ref-table(
  columns: (2.6cm, 1fr),
  header: ([Famiglia], [Che cosa]),
  [C0 ed ESC], [BEL, BS, HT, LF, VT, FF, CR, SO, SI; DECSC e DECRC, IND, NEL, RI, HTS, RIS, DECALN; G0 e G1, con la grafica DEC per le linee],
  [CSI], [i movimenti del cursore, CUP e HVP; ED, EL, ECH; ICH, DCH, IL, DL; SU e SD; DECSTBM; TBC, CHT, CBT; REP; SGR completo, con 16 e 256 colori, il truecolor e i sottoparametri],
  [I modi], [DECCKM, DECOM, DECAWM con l'a capo in sospeso, IRM, LNM, DECTCEM; gli schermi alternativi 47, 1047 e 1049; l'incolla tra parentesi (2004); il focus (1004); il mouse (1000, 1002, 1003, con la codifica SGR 1006); l'output sincronizzato (2026)],
  [Il cursore], [la forma, con DECSCUSR: blocco, sottolineatura o barra, fissa o lampeggiante],
)

Fuori, per ora: sixel, la grafica di kitty e i DCS esotici (@domande). Ciò che
il nucleo non gestisce arriva al Lisp come evento `sequence`.

== Le risposte e gli eventi <risposte-osc>

Certe sequenze sono domande, e il programma aspetta la risposta prima di andare
avanti: la dà il nucleo, subito, dal thread che legge, senza passare dal Lisp.

#ref-table(
  columns: (2.6cm, 1fr),
  header: ([Domanda], [Risposta]),
  [DSR 5 e 6], [lo stato e la posizione del cursore; ConPTY la chiede all'avvio (@pty-windows)],
  [DA1 e DA2], [che terminale è e la sua versione, come xterm],
  [DECRQM], [lo stato di un modo],
  [XTVERSION], [`rsedit` e la versione],
  [OSC 4, 10 e 11], [i colori della palette, del primo piano e dello sfondo],
)

Altre sequenze sono notizie per l'editor, non per lo schermo. Il nucleo le
mette in una coda limitata, e arrivano alla funzione del terminale come
callback dovute, con un tipo (@superficie):

#ref-table(
  columns: (2.6cm, 2.2cm, 1fr),
  header: ([Sequenza], [Tipo], [Che cosa ne fa il modulo]),
  [OSC 0 e 2], [`title`], [il nome del buffer],
  [OSC 7], [`directory`], [la directory del buffer],
  [OSC 8], [`hyperlink`], [il collegamento, segnato anche sulle celle; si apre dal modo copia],
  [OSC 52], [`clipboard`], [secondo `term-clipboard`: per default scrivere negli appunti è permesso e leggerli no; si può chiedere ogni volta, o spegnerlo. Gli appunti hanno un limite di lunghezza],
  [OSC 133], [`prompt`], [i segni del prompt e dei comandi; nel modo copia si salta da un prompt all'altro],
  [BEL], [`bell`], [il campanello dell'editor],
  [OSC 51], [`eval`], [una funzione di shell chiede una chiamata Lisp, come in vterm; solo le funzioni di `term-eval-functions`, per default `find-file` e `message`, e mai da un terminale remoto (@remoto)],
  [le altre], [`sequence`], [il testo della sequenza, se il modulo la vuole],
  [la fine], [`exit`], [lo stato con cui il programma è finito],
)

== L'input <input>

Tasti, incolla, mouse e focus diventano byte nel nucleo, in `term/input.rs`,
secondo i modi che il programma ha chiesto; il Lisp decide solo quali tasti
vanno al programma (@ruolo-tasti).

- *I tasti.* Le frecce secondo DECCKM; i tasti funzione e i modificatori come
  in xterm (Ctrl con la freccia su è `ESC[1;5A`); il tastierino; Meta come un
  ESC davanti.
- *L'incolla.* Con 2004 il testo incollato sta tra `ESC[200~` e `ESC[201~`.
- *Il mouse.* 1000, 1002 e 1003, con la codifica SGR 1006 o con quella di X10.
- *Il focus.* Con 1004, `ESC[I` e `ESC[O` quando la finestra del terminale
  prende e perde il focus.

Dopo: win32-input-mode (`?9001`) su Windows, che porta i tasti come eventi di
console; Option come Meta su macOS, nella GUI (@domande).

// ===========================================================================
= Il pty <pty>
// ===========================================================================

Un modulo `host/pty` con due motori, uno per Unix e uno per Windows, dà la
stessa interfaccia: aprire un pty di una misura, avviarvi uno `Spec`, leggere,
scrivere, ridimensionare, sapere quando il programma finisce e con quale stato,
fermarlo. Ogni programma su un pty si ricorda e si ferma all'uscita come gli
altri figli. La logica è scritta a mano; le dichiarazioni delle funzioni del
sistema vengono da `libc` e `windows-sys`, già nel `Cargo.lock`, che diventano
dipendenze di `rsedit_core` e dell'agente.

La shell predefinita, su Unix, è `$SHELL`; su macOS parte come shell di login,
come in Terminal.app, perché sono i file di login del sistema a mettere nel
`PATH` le directory di `path_helper`. Su Windows è `pwsh`, poi
`powershell.exe`, poi `cmd.exe`; WSL e Git Bash si scelgono in `term-shells`
(@superficie).

== Unix <pty-unix>

- `posix_openpt`, `grantpt`, `unlockpt` e `ptsname` aprono la coppia; il lato
  del programma diventa stdin, stdout e stderr del figlio.
- Nel figlio, con `pre_exec`, `setsid` e poi `TIOCSCTTY`: il pty diventa il
  suo terminale di controllo, e `^C` e il controllo dei lavori funzionano come
  in un terminale vero.
- `IUTF8` su Linux, perché la cancellazione tolga un carattere e non un byte;
  `TIOCSWINSZ` per la misura, che manda `SIGWINCH` al gruppo in primo piano.
- La fine si riconosce da `EIO` o da una lettura di 0 byte dal lato
  dell'editor; poi `waitpid` dà lo stato.

Costanti e prototipi cambiano tra glibc, musl e macOS: per questo le
dichiarazioni vengono da `libc`, e non da blocchi `extern` scritti a mano come
quello di `setsid` oggi.

== Windows <pty-windows>

Su Windows il pty è la ConPTY, che c'è dalla versione 1809 di Windows 10.

- `CreatePseudoConsole` si carica a runtime da `kernel32`: sotto la 1809
  l'editor parte lo stesso, e il terminale dice che non c'è e rimanda a eshell.
- Il programma parte sospeso, con `CreateProcessW` e una lista di attributi
  con `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`; entra in un Job Object che, quando
  l'editor ne chiude l'handle, ferma tutto il suo albero; poi riparte. La riga
  di comando si quota secondo le regole di `CommandLineToArgvW`, e l'ambiente
  passa come blocco.
- Gli handle standard dell'editor non si ereditano: altrimenti il programma
  scriverebbe sulla console dell'editor invece che nella ConPTY.
- `ClosePseudoConsole` aspetta che l'output sia letto: mentre si chiude, un
  thread lo svuota.

ConPTY non passa i byte così come sono: li interpreta, tiene uno schermo suo e
lo ridisegna verso l'editor, soprattutto su Windows 10. Le sue domande
(`ESC[6n` all'avvio, `?9001h`, `?1004h`) vanno servite subito, e la fedeltà ha
il tetto della sua versione. In cambio, un `^C` scritto dall'editor arriva al
programma come `CTRL_C_EVENT`; e ConPTY dà l'UTF-8 e l'arresto di tutto
l'albero dei processi.

Dopo: una `conpty.dll` accanto all'eseguibile, preferita a quella del sistema;
poi `conpty.dll` e `OpenConsole.exe` di Windows Terminal (licenza MIT) dentro
l'eseguibile, dietro una feature come `embedded-agents`, preferiti quando ci
sono. Alzano il tetto senza aspettare gli aggiornamenti di Windows (@domande).

// ===========================================================================
= Lo schermo <schermo>
// ===========================================================================

Un programma in un terminale usa più di ciò che lo schermo di oggi sa dire. Lo
schermo cresce così, per tutti i buffer e non solo per il terminale:

- *`Style`*: oltre a `bold`, `italic`, `underline` e `reverse`, il colore
  attenuato (`dim`), il barrato, il lampeggio, l'invisibile, lo stile della
  sottolineatura (singola, doppia, ondulata, a punti, a trattini) e il suo
  colore.
- *`Color`*, anche per indice, da 0 a 255. La TUI passa l'indice al terminale
  esterno, come tmux, così i colori sono quelli del tema di chi guarda; l'RGB
  serve solo dove la profondità non basta. Dove serve un RGB, i 16 colori di
  base hanno quello di xterm, che un tema può ridefinire.
- *Gli stili scritti dentro.* Un'evidenziazione porta uno stile proprio, oltre
  alla `Face` del registro: il registro cresce soltanto, e un terminale con il
  truecolor lo farebbe crescere senza fine.
- *Il cursore* ha una forma: blocco, sottolineatura o barra.
- *`SCREEN_PROTOCOL`* passa a 2, con i campi nuovi; un client a protocollo 1 è
  rifiutato come oggi #manuale("remoto-protocollo").

== La finestra grafica <gui>

La GUI ha la stessa fedeltà della TUI, con gli stessi attributi e colori. Un
terminale mostra però caratteri che il font di `--font` spesso non ha, come i
CJK e i simboli. Dopo quel font vengono i font di riserva: prima i file dati
con `--fallback-font`, che si può ripetere, poi i font di sistema noti per CJK
e simboli su Linux, macOS e Windows, se ci sono. `--fallback-font` è
un'opzione del client, perché in modalità server disegna il client, con i font
della sua macchina. egui disegna solo glifi monocromatici: niente emoji a
colori.

// ===========================================================================
= Il terminale nell'editor <integrazione>
// ===========================================================================

Una tabella dei terminali, in `editor/terminals.rs`, tiene per ognuno il pty,
la griglia e il buffer; le primitive stanno in `primitives/terminals.rs`. Il
buffer ha il ruolo `terminal` e il modo `term-mode`, e il suo testo non è una
copia dello schermo: la finestra che lo mostra disegna la griglia
#manuale("composizione").

- *La misura.* Il pty ha la misura della finestra che mostra il terminale; in
  modalità server la finestra ha la misura che le dà lo schermo dell'ultimo
  client attivo, e il pty la segue.
- *La rotella.* Scorre lo scrollback, o va al programma se ha chiesto il mouse;
  con Shift resta all'editor.

== I thread <thread>

- *Il parsing nel thread che legge.* Il thread del pty legge, fa il parsing,
  scrive nella griglia, e scrive subito al programma le risposte
  (@risposte-osc). Il thread dei comandi non vede i byte.
- *Un lock per la griglia.* La griglia sta sotto un lock suo, fuori dai
  compartimenti dell'editor, al suo posto nell'ordine dei lock
  #manuale("ordine-lock"). Il thread che legge lo tiene per un pezzo di output
  alla volta, la fotografia per leggere le righe visibili.
- *Gli eventi.* Titolo, directory e gli altri eventi vanno in una coda
  limitata, e arrivano alla funzione del terminale come callback dovute
  #manuale("callback-dovute").
- *Il ridisegno.* Un cambiamento della griglia chiede il ridisegno entro circa
  8 ms, invece dei 40 di `TURN_INTERVAL`: è ciò che porta l'eco di un tasto
  entro un frame. Durante l'output sincronizzato (2026) non si disegna, fino
  alla fine o a un tempo massimo.
- *Nessun accumulo.* Se lo schermo non tiene il passo, la griglia assorbe
  l'output: si perdono solo fotografie intermedie, mai byte, e la memoria non
  cresce.

== Il ruolo e i tasti <ruolo-tasti>

I tasti vanno al programma, come in vterm:

- tutti, tranne `C-c`, prefisso dei comandi del terminale (`C-c C-c` manda
  `^C`), `C-x` e `M-x`; le eccezioni stanno in `term-keymap-exceptions`;
- `C-q` manda il tasto seguente così com'è, anche se è un'eccezione;
- `C-g` va al programma.

Per questo la keymap ha un ripiego per ogni tasto non legato, e non solo per i
caratteri senza modificatori come `character_handler` #manuale("keymap"); nel
terminale il ripiego è `term-send-key`.

Il ruolo `terminal` è una radice chiusa, e lì vim-mode lo rifiuta il nucleo
(`DecidedBy::Core`), come oggi il nucleo ammette sempre `read-only-mode`:
nemmeno `set-minor-mode-policy` lo riapre. vim-mode prenderebbe i tasti che il
programma aspetta; chi vuole i tasti di vim per muoversi e copiare li ha nel
modo copia (@copia).

== Il modo copia <copia>

Per selezionare, cercare e copiare, `C-c C-t` apre il modo copia: un buffer
normale con ruolo `view`, riempito con lo scrollback e lo schermo del momento in
cui ci si entra. Gli stili diventano overlay e il punto sta dove era il
cursore; il programma intanto continua a girare. `q` torna al terminale. Nel
ruolo `view` vim-mode è permesso, come nella modalità copia di tmux.

// ===========================================================================
= Ciò che il Lisp vede <superficie>
// ===========================================================================

Una bozza, da fissare con il codice; i nomi e la forma seguono `process-start`.

#ref-table(
  columns: (6.4cm, 1fr),
  header: ([Nome], [Che cosa]),
  [`(term-start NAME PROGRAM ARGS FUNCTION &key :environment)`], [apre un terminale con il suo buffer; FUNCTION riceve `(NAME KIND VALUE)` per ogni evento (@risposte-osc); in una directory remota il pty lo apre l'agente (@remoto)],
  [`term-send-key`], [il ripiego della keymap: codifica il tasto secondo i modi e lo manda],
  [`term-send-string`], [manda testo al programma, come un incolla],
  [`term-copy`], [apre il modo copia (@copia)],
  [`term-stop`], [ferma il programma],
  [`term-list`], [i terminali aperti],
  [`M-x term`], [un terminale con la shell predefinita; con `C-u` si sceglie la shell],
)

#ref-table(
  columns: (5cm, 1fr),
  header: ([Impostazione], [Per default]),
  [`term-scrollback-lines`], [10000],
  [`term-name`], [`"xterm-256color"`],
  [`term-shells`], [le shell di ogni sistema (@pty), con il rilevamento delle shell installate in comune con eshell],
  [`term-keymap-exceptions`], [`C-c`, `C-x`, `M-x`],
  [`term-eval-functions`], [`(find-file message)`],
  [`term-clipboard`], [scrivere sì, leggere no],
  [`term-palette`], [l'RGB dei 16 colori di base, dove serve un RGB; per default quello del tema],
  [`eshell-visual-commands`], [vim, less, htop, top, ssh…],
)

La pagina del manuale sarà `man/term.txt`.

// ===========================================================================
= Il terminale su un'altra macchina <remoto>
// ===========================================================================

In una directory `/ssh:` il pty, o la ConPTY se quella macchina è Windows, lo
apre l'agente. Servono due operazioni nuove dell'agente, accanto a `Op::Spawn`
e `Op::Signal`: aprire un pty di una misura e ridimensionarlo. I byte passano
sul canale del processo, come per i processi remoti di oggi
#manuale("remoto-processi"). Parser e griglia restano qui: la rete porta solo
l'output del programma e i tasti. OSC 51 da un terminale remoto è spento: chi
controlla l'altra macchina non sceglie che cosa esegue l'editor.

// ===========================================================================
= eshell e il terminale <eshell>
// ===========================================================================

eshell resta la shell a righe dell'editor, su pipe, e il terminale non la
sostituisce. Quattro ponti li legano:

+ *I colori nelle righe.* Un interprete «a righe», in `term/lines.rs`, capisce
  SGR, `\r`, `\b` e la cancellazione della riga, e rende testo e stili. eshell,
  compile e shell-command colorano così l'output con overlay invece di togliere
  le sequenze, e una barra di avanzamento resta su una riga. OSC 7 si legge e
  si toglie; ogni altra sequenza si toglie.
+ *I comandi visuali.* Un comando di `eshell-visual-commands` (vim, less,
  htop, top, ssh…) lanciato da eshell si apre in un terminale.
+ *Il Lisp dalla shell.* In eshell il Lisp si chiama direttamente; nel
  terminale lo chiede una funzione di shell con OSC 51, nei limiti di
  `term-eval-functions` (@risposte-osc).
+ *Le shell.* `term-shells` è separata da `eshell-shells`, ma il rilevamento
  delle shell installate è in comune.

eshell su un pty è da decidere dopo (@domande).

// ===========================================================================
= Le prestazioni <prestazioni>
// ===========================================================================

#ref-table(
  columns: (1fr, 3.6cm),
  header: ([Misura], [Obiettivo]),
  [parser, semantica e griglia, su testo semplice, nel nucleo], [almeno 100 MB/s],
  [l'eco di un tasto, dal tasto allo schermo], [entro un frame],
  [la fotografia di un terminale di 200×60], [sotto i 5 ms],
)

Le misure entrano nella suite delle prestazioni di `PERFORMANCE.md`: il testo
semplice, il testo pieno di SGR e il percorso dal byte al ridisegno. Le rendono
possibili i tratti stampabili interi (@parser), le celle piccole e senza
allocazioni (@griglia), le righe danneggiate e il ridisegno svelto (@thread).

// ===========================================================================
= I test <test>
// ===========================================================================

- *I test d'oro.* Un file di byte e la griglia attesa, in un formato di dump
  leggibile: prima flussi scritti a mano, uno per famiglia di sequenze, poi
  flussi registrati con `script` da bash, vim, less, htop e tmux.
- *Il parser contro `vte`.* Gli stessi byte casuali, da un seme fisso, devono
  dare gli stessi eventi. `vte` è solo una dipendenza dei test.
- *I pty, su tre sistemi.* Il workflow di rilascio esegue oggi tutti i test su
  Linux, su macOS solo i gruppi del remoto e del server, su Windows nessuno; i
  test dei pty si aggiungono sui runner `macos-15` e `windows-2022`. La
  compilazione incrociata prova che il codice compila, non che un pty si apre.
- *A mano.* vttest ed esctest, dentro il terminale.

// ===========================================================================
= Le fasi <fasi>
// ===========================================================================

Ogni fase si chiude con i test verdi e lascia un editor che funziona; le prime
cinque non cambiano nulla di ciò che l'utente vede. Ognuna porta la sua parte
del capitolo del manuale sul terminale e delle pagine, come vuole la lista di
controllo di `documentazione.typ`, e ciò che passa nel manuale esce da questo
progetto.

#ref-table(
  columns: (0.7cm, 5.6cm, 4.6cm, 1fr),
  header: ([], [Che cosa], [Come si prova], [Alla fine]),
  [1], [il parser, `term/parser.rs`], [gli eventi attesi per ogni famiglia; l'UTF-8 spezzato a ogni byte; il confronto con `vte` su byte casuali], [un parser che regge qualunque byte],
  [2], [la griglia, gli stili delle celle, lo scrollback, il reflow], [i test della griglia; il reflow avanti e indietro senza perdere testo], [celle di circa 8 byte],
  [3], [la semantica di xterm], [i test d'oro scritti a mano], [un terminale senza processo, che si prova con dei byte],
  [4], [le risposte, gli eventi, la codifica dell'input], [le risposte nella coda; ogni tasto come in xterm], [tutto ciò che il programma vede, tranne il pty],
  [5], [il pty su Unix e Windows; i test in CI], [`stty size`, `tty`, `^C`, il ridimensionamento; ConPTY sul runner Windows], [un programma vero in un pty, su tre sistemi],
  [6], [lo schermo: gli stili, i colori per indice, il cursore, il protocollo 2; TUI e GUI con i font di riserva], [l'andata e il ritorno della fotografia; ogni attributo in TUI e GUI], [uno schermo che sa dire ciò che un terminale usa],
  [7], [il terminale nell'editor: tabella, thread, eventi, primitive, ruolo, keymap], [un `sh` vero che esegue `echo`; vim-mode rifiutato], [`term-start` funziona, senza disegno],
  [8], [il disegno e il modo copia], [la fotografia di una finestra terminale; il ridisegno entro 8 ms; `term-copy`], [un terminale sullo schermo],
  [9], [il modulo Lisp `term` e `man/term.txt`], [`M-x term`; `C-c C-c`; il titolo che rinomina il buffer], [il terminale per l'utente],
  [10], [il terminale su un'altra macchina], [`sh` attraverso l'agente, come i test dei processi remoti], [un terminale remoto],
  [11], [i colori e le righe in eshell, compile e shell-command; i comandi visuali], [SGR e `\r` nei test di eshell, shell e compile], [i quattro ponti],
  [12], [le misure, i test d'oro registrati, la chiusura del progetto], [la suite delle prestazioni; vttest ed esctest a mano], [ciò che resta valido nel manuale; il documento si toglie],
)

// ===========================================================================
= Le decisioni <decisioni>
// ===========================================================================

+ *Il meccanismo in Rust, le regole in Lisp.* Il Lisp a ogni byte resta sotto
  1 MB/s, e a ogni sequenza fa aspettare secondi un `git log --color`
  (@confine). In Rust stanno il pty, il parser, la griglia, la semantica, le
  risposte e la codifica dell'input; in risp ciò che è una scelta. Scartati: il
  Lisp a ogni sequenza, per le misure; e rendere prima più veloce risp, che è
  un progetto a sé.
+ *La griglia in Rust è la verità.* Lo schermo, quello alternativo e lo
  scrollback stanno in celle, e la finestra le disegna. Scartati: un buffer di
  testo con overlay, che perde la griglia esatta e fa di ogni aggiornamento una
  modifica al testo; e una vista che si comporti da buffer (`BufferTrait`),
  impossibile perché `EditorState<B>` ha un solo tipo di buffer.
+ *xterm come riferimento.* È il terminale che gli altri imitano e che i
  programmi cercano con `TERM=xterm-256color`, e vttest ed esctest lo misurano.
  Fuori, per ora, la grafica (sixel, kitty).
+ *Parser e pty scritti a mano.* La macchina a stati di Williams sta in poche
  centinaia di righe, e scriverla qui dà i tratti stampabili interi e i limiti
  che servono; il pty è, per sistema, poche funzioni. Scartati: `vte` a
  runtime, che consegna un carattere alla volta e risparmierebbe circa 830
  righe; `portable-pty`, 18 crate su Unix e 25 su Windows, con un modello dei
  processi che duplica `host/process.rs`; `alacritty_terminal`, 11~700 righe e
  da 33 a 43 crate, con una semantica e una griglia sue, contro il confine.
+ *Le dichiarazioni da `libc` e `windows-sys`.* Costanti e prototipi dei pty
  cambiano tra glibc, musl e macOS, e i due crate sono già nel `Cargo.lock`.
  Scartati: i blocchi `extern` scritti a mano, come quello di `setsid`.
+ *La ConPTY del sistema, caricata a runtime.* C'è dalla 1809, e caricarla a
  runtime lascia partire l'editor anche dove manca; lì il terminale non c'è, e
  si rimanda a eshell. La ConPTY dentro l'eseguibile viene dopo, dietro una
  feature (@domande).
+ *I tasti alla vterm.* Un programma a schermo intero vuole quasi tutti i
  tasti; all'editor restano `C-c` come prefisso, `C-x` e `M-x`, e `C-q` manda
  al programma anche quelli.
+ *Un ruolo chiuso per il terminale.* vim-mode nel terminale prenderebbe i
  tasti del programma: il nucleo lo rifiuta, e nessuna regola dell'utente lo
  riapre. vim-mode resta nel modo copia, che è un buffer `view`.
+ *Il modo copia in un buffer a parte.* Un buffer normale ha già la ricerca, la
  selezione, gli overlay e vim-mode; riempirlo all'entrata costa una copia
  dello scrollback, una volta.
+ *Lo schermo cresce per tutti.* Gli attributi nuovi, i colori per indice, gli
  stili scritti nelle evidenziazioni e la forma del cursore entrano in `Style`,
  in `Color` e nella fotografia, con il protocollo 2. Passare l'indice alla TUI
  tiene i colori del tema di chi guarda, come fa tmux; gli stili scritti dentro
  tengono fermo il registro delle facce.
+ *Il reflow come kitty, WezTerm e Windows Terminal.* xterm non ricompone le
  righe, ma chi allarga una finestra se lo aspetta. Lo schermo alternativo
  resta fuori, e su Windows anche lo schermo visibile, che ridisegna ConPTY.
+ *La larghezza per carattere.* Con `unicode-width` e la regola di
  `char_cells`, perché la griglia e lo schermo contino le colonne allo stesso
  modo; il modo 2027 dopo.
+ *Lo scrollback in memoria.* 10~000 righe per default, circa 8 byte per cella,
  senza gli spazi finali: al più circa 16 MB a 200 colonne. Non si salva su
  disco.
+ *Il ridisegno entro 8 ms.* Con i 40 ms di oggi l'eco di un tasto si vede in
  ritardo; il terminale chiede un ridisegno più svelto, e solo quando la sua
  griglia cambia.
+ *OSC 52 e OSC 51 con prudenza.* Scrivere negli appunti è comodo e innocuo;
  leggerli permetterebbe a un programma di prendere ciò che l'utente ha
  copiato, una password per esempio. Una chiamata Lisp con OSC 51 la può
  chiedere anche un file mostrato con `cat`: per questo solo le funzioni della
  lista, e mai da un'altra macchina.
+ *Le shell predefinite.* `$SHELL` su Unix, di login su macOS come in
  Terminal.app; su Windows `pwsh`, `powershell.exe` e `cmd.exe`, in
  quest'ordine; WSL e Git Bash a scelta.
+ *eshell resta.* È la shell a righe dell'editor, con l'output come testo in un
  buffer; il terminale serve ai programmi a schermo intero. I quattro ponti
  (@eshell) li tengono vicini; eshell su un pty è una domanda aperta.
+ *I test anche su macOS e Windows.* La compilazione incrociata non prova che
  un pty si apre: i test dei pty girano sui runner della CI.

// ===========================================================================
= Domande aperte <domande>
// ===========================================================================

- *eshell su un pty.* Darebbe a eshell i programmi che senza un terminale si
  comportano in un altro modo, ma riempirebbe il suo output di sequenze; si
  decide dopo i ponti (@eshell).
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
- *La grafica* (sixel, kitty): fuori per ora; se e quando, dopo la fedeltà del
  testo.
