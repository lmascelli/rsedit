#import "style.typ": *

#show: preamble.with(
  title: "Le tab",
  subtitle: [Tab normali nel nucleo, e i progetti nelle loro tab per chi le vuole --- progetto],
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

// Una cella disegnata di uno schermo: un rettangolo con il suo testo.
#let cella(x, y, w, h, corpo, fill: white, size: 7pt) = place(
  dx: x,
  dy: y,
  rect(width: w, height: h, fill: fill, stroke: 0.5pt + dim, inset: (x: 3pt, y: 2pt))[
    #set text(size: size)
    #set par(justify: false)
    #corpo
  ],
)

#outline(depth: 2, indent: auto)

// ===========================================================================
= In breve <in-breve>
// ===========================================================================

Questo è il progetto di una funzione che non c'è ancora: le tab. Le tab del
nucleo sono tab normali, come quelle di Emacs: ognuna è una disposizione di
finestre con un nome, e si passa dall'una all'altra con un tasto o con un clic
sulla barra. I buffer, le shell, le uscite dei comandi e i risultati di `M-g n`
restano dell'editor, come oggi.

Sopra le tab il modulo dei progetti costruisce le tab dei progetti, quando
l'utente le accende con `project-tab-mode`. `C-x p p` apre allora ogni progetto
nella sua tab, associata al progetto: lì `C-x b`, la lista dei buffer, il menu
Buffers e il completamento offrono solo i buffer del progetto, `M-x eshell` e
`C-c c` vanno alla shell e alla compilazione del progetto, `M-g n` percorre i
risultati della tab, e `C-x t 2` fa un'altra tab dello stesso progetto. Ognuna
di queste cose ha la sua variabile, letta ogni volta che serve: si cambiano a
runtime.

Il nucleo non sa che cosa sia un progetto. Dà le tab, i dati di una tab, tre
hook, la storia di ogni finestra e due primitive; l'interprete non cambia. Come
vuole `documentazione.typ` per ciò che non è ancora scritto, il documento dice i
mattoni che usa e ciò che manca; quando il codice ci sarà, ciò che resta valido
passerà nei manuali e il progetto si toglierà.

#key[
  *Le regole, in sei righe.*
  + *Una tab è una disposizione di finestre*, con un nome e dei dati. Buffer,
    shell e risultati restano dell'editor.
  + *Il nucleo non sa che cosa sia un progetto*: dà tab, dati, hook e poche
    primitive, e non decide nulla per conto di un modulo.
  + *Le tab dei progetti sono del modulo dei progetti*, accese e regolate a
    runtime con variabili.
  + *I buffer di un progetto si trovano, non si registrano*: sono quelli che
    `project-buffers` riconosce, come oggi per `C-x p b`.
  + *La barra si vede solo con più di una tab*, salvo che l'utente la voglia
    sempre, o mai.
  + *Con una tab sola, o senza `project-tab-mode`, l'editor è quello di oggi.*
    Cambia una cosa sola, per tutti: chiuso un buffer, una finestra torna a
    quello che mostrava prima.
]

Chi usa l'editor vedrà questo:

```text
C-x t 2              una tab nuova, con il buffer in cui si è
C-x t o, C-<tab>     la tab dopo; C-x t O, C-S-<tab> quella prima
C-x t RET            una tab per nome, o una nuova con quel nome
C-x t r, C-x t 0     rinomina la tab; la chiude, e i buffer restano
C-x k                la finestra torna al buffer che mostrava prima
C-x p p              con project-tab-mode, il progetto nella sua tab:
                     C-x b, M-x eshell, C-c c e M-g n restano nel progetto
```

== Dove starà che cosa <dove>

I percorsi sono relativi a `core/src/`, come nel manuale.

#ref-table(
  columns: (5.1cm, 1fr),
  header: ([Percorso], [Contenuto]),
  [`managers/tabs.rs` (nuovo)], [Il compartimento `Tabs`: le tab nell'ordine della barra, la scelta, i nomi e i dati di ogni tab (@compartimento).],
  [`managers/windows.rs`, `ui/windows.rs`], [Gli alberi delle tab nascoste accanto a quello in vista, e le colonne dell'ultima barra (@finestre-tab); la storia di ogni finestra (@storia).],
  [`editor/tabs.rs` (nuovo)], [La metà della facciata di `Tabs`: creare, scegliere e chiudere una tab, con i suoi hook (@cambio).],
  [`editor/buffers.rs`], [`close_buffer` rimanda ogni finestra al suo buffer di prima (@storia).],
  [`ui/tab_bar.rs` (nuovo)], [`TabId` e la barra: le etichette e le loro colonne, composte per la fotografia (@barra).],
  [`primitives/tabs.rs` (nuovo)], [Le primitive delle tab e dei loro dati, e i comandi che fanno una cosa sola (@superficie).],
  [`primitives/commands.rs`, `primitives/results.rs`], [`recent-buffer-names` e `set-results-buffer` (@primitive-moduli).],
  [`ui/frame.rs`], [Il campo `tab_bar` di `FrameSnapshot` (@barra).],
  [`screen/snapshot.rs`, `screen/mod.rs`], [La barra sul filo; `SCREEN_PROTOCOL` passa a 2 (@filo).],
  [`../../src/tui/`, `../../src/gui/`], [Disegnano la riga della barra.],
  [`../lisp/features/tabs.lisp` (nuovo)], [I comandi e i tasti `C-x t` (@comandi).],
  [`../lisp/base/commands.lisp` e cinque moduli di `features/`], [Gli agganci con cui un modulo decide quali buffer si offrono, e dove vanno la shell e la compilazione: in `buffer-list.lisp`, `completion-at-point.lisp`, `menus.lisp`, `eshell.lisp` e `compile.lisp` (@agganci).],
  [`../lisp/features/vim.lisp`], [`gt`, `gT` e i comandi Ex delle tab.],
  [`../lisp/features/project.lisp`], [Le tab dei progetti (@progetto-tab).],
)

// ===========================================================================
= I mattoni che ci sono <mattoni>
// ===========================================================================

Il nucleo ha già quasi tutto ciò che le tab chiedono; il modulo dei progetti ha
già quasi tutto ciò che chiedono le tab dei progetti.

#ref-table(
  columns: (5.4cm, 1fr),
  header: ([Mattone], [Che cosa dà]),
  [I compartimenti e le loro regole #manuale("regole-compartimenti")], [Un posto per ogni fatto, sotto il suo lock. Le tab sono un fatto nuovo; i loro alberi di finestre stanno dove stanno già le finestre.],
  [L'albero delle finestre, il focus e `follow_focus` #manuale("finestre")], [Una disposizione di finestre è già un valore, `LayoutNode` più il focus: metterla da parte e riprenderla è ciò che fa una tab. Il punto di una finestra senza focus è un marcatore, che segue le modifiche anche mentre la tab è nascosta.],
  [`Window::show` e `close_buffer` #manuale("finestre")], [Ogni cambio del buffer di una finestra passa da `show`, tranne la rinomina: è lì che si annota la storia. `close_buffer` ripunta già ogni finestra che mostrava il buffer chiuso, oggi verso il buffer più recente dell'editor.],
  [I dati del buffer #manuale("primitive-buffer")], [`buffer-put` e `buffer-get`, che i moduli usano in quasi duecento punti: i dati di una tab sono la stessa cosa per una tab.],
  [Gli hook per nome #manuale("modi")], [`add-hook` con un modo nil; funzioni senza argomenti, e ciò che serve in variabili, come `closed-buffer-name` per `after-close-hook`.],
  [La fotografia e l'area messaggi #manuale("snapshot")], [Le finestre si compongono già in un rettangolo che il frame accorcia, in basso per l'area messaggi; la barra lo accorcia in alto.],
  [Le liste di risultati #manuale("risultati")], [`results-buffer` dice quale lista percorre `M-g n`; manca il modo di rimetterne una.],
  [Il modulo dei progetti #manuale("mod-project")], [Le radici, `project-buffers` (i buffer trovati, non registrati), `project-with-root`, la shell e la compilazione del progetto in `*NOME-eshell*` e `*NOME-compile*`.],
  [`locate-dominating-file`], [Ricorda le sue risposte: riconoscere i buffer di un progetto non va sul disco a ogni domanda (@prestazioni).],
)

Ciò che manca al nucleo:

- un posto per le tab e i loro alberi di finestre (@modello);
- la barra (@barra);
- la storia di ogni finestra (@storia);
- i dati di una tab e tre hook (@dati-tab, @cambio);
- per i moduli, l'ordine d'uso dei buffer e il modo di rimettere una lista di
  risultati (@primitive-moduli).

All'interprete non manca nulla.

// ===========================================================================
= Le tab nel nucleo <modello>
// ===========================================================================

Una tab ha:

- un numero, `TabId`, che non torna mai, come quello di una finestra;
- un nome, unico tra le tab: quello dato quando nasce, o il più piccolo numero
  libero, `"1"`, `"2"`, …; si cambia con `C-x t r`;
- un posto nella barra;
- le sue finestre: un albero e il suo focus;
- dei dati: valori Lisp per chiave, che i moduli mettono e leggono.

L'editor ha sempre almeno una tab, quella con cui parte, `"1"`. Una sola è
#emph[scelta]: quella le cui finestre sono sullo schermo. Una tab non ha buffer
suoi: ogni buffer è di tutte le tab, come oggi è di tutte le finestre. Che una
tab elenchi solo alcuni buffer lo decide un modulo, attraverso un aggancio
(@agganci).

#figure(
  canvas(height: 6.3cm)[
    #group(0.1cm, 0.35cm, 16.0cm, 1.35cm, [il modulo dei progetti (Lisp)])
    #node(8.1cm, 1.02cm, 15.2cm, 0.75cm, [`project.lisp`: `project-tab-mode` e le altre variabili; la tab del progetto, i suoi buffer, la sua shell, i suoi risultati])

    #group(0.1cm, 2.25cm, 16.0cm, 1.6cm, [i moduli (Lisp)])
    #node(2.6cm, 3.08cm, 4.6cm, 0.95cm, [`tabs.lisp`: i comandi\ e i tasti `C-x t`])
    #node(8.1cm, 3.08cm, 5.2cm, 0.95cm, [`listed-buffer-names`: `C-x b`,\ `C-x C-b`, menu, completamento])
    #node(13.6cm, 3.08cm, 4.6cm, 0.95cm, [`eshell-open-function`,\ `compile-run-function`])

    #group(0.1cm, 4.4cm, 16.0cm, 1.6cm, [il nucleo (Rust)])
    #node(2.6cm, 5.23cm, 4.6cm, 0.95cm, [`Tabs` (nuovo): nomi,\ ordine, scelta, dati])
    #node(8.1cm, 5.23cm, 5.2cm, 0.95cm, [`Windows`: un albero per tab,\ la storia di ogni finestra], fill: paper)
    #node(13.6cm, 5.23cm, 4.6cm, 0.95cm, [la barra; `recent-buffer-names`,\ `set-results-buffer`])
  ],
  caption: [
    Chi fa che cosa. Ogni strato usa quello sotto: il modulo dei progetti
    imposta gli agganci dei moduli e usa dati, hook e primitive del nucleo; il
    nucleo non chiama chi sta sopra, se non attraverso gli hook. La casella
    colorata è un compartimento che c'è già, e cambia.
  ],
)

== Il compartimento `Tabs` <compartimento>

```rust
pub struct Tabs<B: BufferTrait> {
    tabs: Vec<Tab<B>>,      // nell'ordine della barra
    selected: TabId,
    recent: Vec<TabId>,     // le scelte, dalla più recente
    next_id: usize,
}

pub struct Tab<B: BufferTrait> {
    id: TabId,
    name: String,
    data: HashMap<String, ELispExp<B>>,
}
```

L'invariante: la lista non è mai vuota, `selected` nomina una tab della lista,
due tab non hanno lo stesso nome, e un id non torna. Le operazioni rispondono
con verdetti, come quelle delle finestre: `add` rifiuta un nome già usato;
`remove` non toglie l'ultima tab e, se toglie quella scelta, sceglie la più
recente delle altre e lo dice (`TabRemoved::Reselect(id)`), perché il cambio di
finestre che ne segue è della facciata. `rename`, `move_to` e i dati sono
scritture di un campo.

Il compartimento segue le regole di tutti #manuale("regole-compartimenti"):
conserva valori Lisp, i dati, e non li valuta, come `Modes`; non raggiunge
`Windows` né `Buffers`; non fa nulla di lento. Nell'ordine dei lock
#manuale("ordine-lock") è una foglia: si prende da solo, e nessun altro lock si
prende mentre lo si tiene.

== Le finestre di una tab <finestre-tab>

`Windows` tiene l'albero in vista con il numero della sua tab e, per ogni tab
nascosta, il suo albero con l'id della finestra che aveva il focus. Tiene anche
le colonne che l'ultima barra ha dato a ogni tab, come tiene il rettangolo di
ogni finestra (@barra). Le flottanti, il trascinamento e l'ultimo clic sono del
frame, e restano. Gli id delle finestre sono unici in tutto l'editor: un albero
nascosto tiene i suoi, e `next_id` è uno.

Fuori da un cambio la tab in vista è la scelta, e ogni altra tab ha un albero da
parte, con il focus su una delle sue finestre: lo tiene la facciata, che crea,
sceglie e chiude le tab nei due compartimenti (@cambio). Le operazioni nuove di
`Windows` sono due: `switch_tab(a)` mette da parte l'albero in vista sotto la
sua tab e prende quello di `a`, o ne fa uno con una finestra se `a` è nuova;
`drop_tab` butta l'albero di una tab chiusa. `rename_buffer`, che oggi rinomina
nelle finestre in vista, rinomina in tutti gli alberi, e la chiusura di un
buffer li ripunta tutti (@storia).

Le primitive delle finestre --- `select-window`, `window-buffer`,
`delete-window`, il giro di `C-x o` --- vedono solo l'albero in vista: una
finestra di una tab nascosta è come se non ci fosse, finché la sua tab non
torna. Quando una tab si nasconde, la sua finestra con il focus prende un
marcatore per il punto del suo buffer, come fa oggi una finestra che perde il
focus; tornando, `follow_focus` glielo restituisce. Il punto di ogni finestra
resta dov'era, e segue le modifiche fatte intanto dalle altre tab.

== La storia di ogni finestra <storia>

Ogni finestra ricorda i buffer che ha mostrato prima, dal più recente, senza
ripetizioni e senza quello che mostra: al più sedici nomi. `Window::show`, da
cui passa ogni cambio di buffer, vi mette quello che lascia; `rename_buffer`
rinomina anche lì. Le finestre del prompt e le flottanti non ne hanno bisogno:
le une durano una domanda, le altre si chiudono con il loro buffer.

Quando un buffer si chiude, ogni finestra che lo mostrava, in ogni albero, torna
al primo buffer della sua storia che c'è ancora; se non ce n'è, al più recente
dell'editor, come oggi; poi a `*scratch*`. È ciò che fa Emacs, che chiama
`switch-to-prev-buffer` sulla lista `window-prev-buffers` di ogni finestra.
`close_buffer` lo fa in tre passi:

+ dalla porta di `buffers`, i nomi che restano --- tutti tranne quello che si
  chiude e quello del minibuffer --- e il più recente dell'editor come ripiego:
  presi prima di `windows`, perché la porta di un compartimento non richiama la
  facciata #manuale("coppie");
+ in `windows_mut`, per ogni finestra di ogni albero che mostrava il buffer,
  `show` del primo nome della sua storia che resta, o del ripiego; e il nome
  chiuso esce da tutte le storie;
+ il buffer corrente diventa quello che la finestra con il focus mostra ora,
  come oggi diventa quello verso cui le finestre sono state ripuntate.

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
  caption: [
    Due finestre, una per tab, mostrano il buffer che si chiude. Ognuna torna
    al primo buffer della sua storia, anche quella della tab nascosta. Oggi
    tutte e due mostrerebbero il buffer più recente dell'editor, lo stesso per
    tutte.
  ],
)

Senza tab cambia poco: con una finestra sola il buffer di prima della finestra è
quasi sempre il più recente dell'editor; con più finestre ognuna torna al suo.
In una tab di progetto vuol dire che una finestra torna a un buffer del progetto
che mostrava, e non a quello di un altro progetto usato per ultimo altrove.

== Il cambio di tab <cambio>

`EditorState::select_tab`, sul thread dei comandi:

+ è rifiutato mentre il prompt del minibuffer è aperto (`minibuffer_is_open`),
  e un messaggio lo dice;
+ le flottanti si chiudono, restituendo il focus come fanno chiudendosi: la
  finestra a cui lo restituirebbero è nell'albero che se ne va;
+ la finestra con il focus prende come marcatore il punto del suo buffer;
+ `windows_mut`: `switch_tab(nuova)`;
+ `tabs_mut`: `select(nuova)`;
+ `follow_focus` sulla finestra con il focus dell'albero arrivato: il suo
  buffer diventa corrente;
+ `after-select-tab-hook` gira, con `previous-tab` che nomina la tab lasciata.

Nessun passo tiene due lock. Tra il quarto e il quinto `Windows` mostra la tab
nuova e `Tabs` nomina ancora la vecchia, come il buffer corrente, in `Buffers`,
e quello della finestra con il focus, in `Windows`, finché `follow_focus` non li
rimette d'accordo. La fotografia, che il front-end compone sul suo thread, non
vede la differenza: la tab da evidenziare nella barra la chiede a `Windows`,
sotto il lock delle finestre che disegna (@barra).

Creare una tab: `Tabs::add` la mette dopo la scelta, poi la si sceglie come
sopra, con un albero di una finestra che mostra il buffer corrente; poi gira
`after-make-tab-hook`, con la tab nuova già scelta e `previous-tab` che nomina
quella da cui è nata: un modulo può darle dei dati senza nominarla. Chiuderla:
`before-close-tab-hook` gira con `closing-tab` che nomina la tab che si chiude,
che può non essere la scelta; se lo è, si sceglie la più recente delle altre;
poi `Windows::drop_tab` e `Tabs::remove`. I buffer restano tutti. L'ultima tab
non si chiude.

== I dati della tab <dati-tab>

`(tab-put KEY VALUE &optional TAB)` e `(tab-get KEY &optional TAB)` sono per
una tab ciò che `buffer-put` e `buffer-get` sono per un buffer: un valore Lisp
qualunque sotto una chiave, conservato e mai valutato, che se ne va con la tab.
TAB è il numero di una tab o il suo nome; nil, o assente, è la tab scelta. Il
modulo dei progetti vi tiene la radice del progetto della tab, sotto
`project-root`, e la sua lista di risultati, sotto `project-results`.

I dati non si salvano nella sessione: le tab stesse non si salvano, per ora
(@domande).

== Due primitive per i moduli <primitive-moduli>

#ref-table(
  columns: (4.6cm, 1fr),
  header: ([Primitiva], [Che cosa fa, e perché serve]),
  [`(recent-buffer-names)`], [I nomi dei buffer, da quello corrente più di recente; quello del minibuffer escluso, quelli mai stati correnti in fondo, in ordine alfabetico. La legge dalla lista `recency` di `Buffers`, saltando i nomi di buffer che non ci sono più, come fa `other-buffer`. Oggi il Lisp ha `all-buffer-names`, in ordine alfabetico, e `other-buffer`, che dà solo il primo: per proporre in `C-x b` l'ultimo buffer del progetto usato serve l'ordine intero.],
  [`(set-results-buffer BUFFER)`], [Fa della lista in BUFFER quella che `M-g n` percorre; con nil la dimentica. Restituisce BUFFER, o nil quando BUFFER non ha una lista attaccata con `results-put`, e allora non cambia nulla. Con `results-buffer`, che c'è già, un modulo salva e rimette la lista di ogni tab.],
)

// ===========================================================================
= Lo schermo <schermo>
// ===========================================================================

== La barra delle tab <barra>

La barra è la prima riga del frame, quando si vede. `tab-bar-show` dice quando:
1, il default, la mostra solo con più di una tab; t sempre; nil mai. Con una tab
sola, o finché nessuno ne crea un'altra, la barra non c'è e il frame è quello di
oggi, a meno che l'utente non scelga t. Quando la barra compare o sparisce, le
finestre si ricompongono nel frame meno quella riga, come per un frame che
cambia altezza; come oggi si compongono nel frame meno le righe dell'area
messaggi #manuale("area-messaggi").

La compone il nucleo, nella fotografia: i nomi e l'ordine vengono da `Tabs`,
letti prima delle finestre come gli altri campi piccoli; la tab in vista e il
buffer di `%b` da `Windows`, sotto il lock con cui si compongono le finestre,
così che la barra evidenzi sempre la tab di cui si disegnano le finestre
#manuale("snapshot"). `ui/tab_bar.rs` fa, dalle etichette e dalla larghezza, una
`TabBar`: per ogni tab l'etichetta, la colonna, la larghezza e se è la scelta.
`FrameSnapshot` la porta in un campo nuovo, `tab_bar: Option<TabBar>`, vuoto
quando la barra non si vede, e il front-end la disegna come disegna una riga di
stato. L'etichetta è `tab-bar-label-format` espansa per la tab, con gli escape
della riga di stato dove valgono: `%n` il nome, `%i` il posto da 1, `%b` il
buffer della finestra con il focus della tab; il default è `" %n "`. Quando le
etichette non stanno nella riga, la barra scorre fino a mostrare la scelta, con
`<` e `>` ai bordi. Le facce sono quelle di Emacs: `tab-bar` per la riga,
`tab-bar-tab` per la scelta, `tab-bar-tab-inactive` per le altre; un tema che
non le nomina dà quelle della riga di stato #manuale("facce").

#figure(
  canvas(height: 5.0cm)[
    #cella(0.4cm, 0.3cm, 9.6cm, 0.5cm, [], fill: paper)
    #cella(0.5cm, 0.36cm, 0.8cm, 0.38cm, [*1*], fill: accent.lighten(75%))
    #cella(1.4cm, 0.36cm, 1.4cm, 0.38cm, [rsedit], fill: paper)
    #cella(2.9cm, 0.36cm, 1.1cm, 0.38cm, [risp], fill: paper)
    #cella(0.4cm, 0.8cm, 4.8cm, 2.7cm, [`main.rs` …])
    #cella(5.2cm, 0.8cm, 4.8cm, 2.7cm, [`*eshell*` …])
    #cella(0.4cm, 3.5cm, 4.8cm, 0.4cm, [`-- main.rs   (Rust)`], fill: dim.lighten(70%))
    #cella(5.2cm, 3.5cm, 4.8cm, 0.4cm, [`-- *eshell*   (eshell)`], fill: dim.lighten(85%))
    #cella(0.4cm, 3.9cm, 9.6cm, 0.45cm, [l'area messaggi])

    #note(10.5cm, 0.38cm)[riga 0: la barra, composta dal nucleo,\ solo con più di una tab]
    #note(10.5cm, 1.9cm)[le finestre della tab scelta,\ nel frame meno la barra]
    #note(10.5cm, 3.95cm)[l'area messaggi, del frame]
  ],
  caption: [
    Il frame con la barra: tre tab, la prima scelta. Le finestre sono quelle
    della tab scelta; barra, area messaggi e flottanti sono del frame. La barra
    dei menu, quando c'è, la disegna il front-end sopra il frame.
  ],
)

Il mouse: `handle_mouse_event` chiede a `Windows::hit_test` che cosa c'è sotto
il puntatore, e la riga della barra, quando si vede, viene prima delle finestre.
Un clic sceglie la tab sotto il puntatore, il tasto centrale la chiude, la
rotella sulla barra va alla tab dopo o a quella prima. Le colonne vengono
dall'ultima barra composta, che `Windows` ricorda come ricorda il rettangolo di
ogni finestra: si clicca su ciò che si è visto. I due front-end e il
client del taglio allo schermo disegnano la riga con le facce che la fotografia
porta; la barra dei menu, che disegnano loro sopra il frame, resta sopra quella
delle tab.

== Sul filo <filo>

Il taglio allo schermo #manuale("remoto-schermo") porta la fotografia, intera o
come differenza da quella che il client ha #manuale("remoto-protocollo").
`screen/snapshot.rs` scrive e legge il campo nuovo --- per ogni tab
l'etichetta, la colonna, la larghezza, la scelta --- e in una differenza lo
scrive solo quando la barra è cambiata, come il tema. `SCREEN_PROTOCOL` passa da
1 a 2: un client dell'altra versione è rifiutato al saluto, come per ogni
cambiamento della fotografia. Il clic sulla barra viaggia come ogni evento del
mouse, e lo risolve il server.

// ===========================================================================
= I comandi e i tasti <comandi>
// ===========================================================================

I comandi che fanno una cosa sola --- `tab-new`, `tab-close`, `tab-rename`,
`tab-move` --- sono del nucleo, in `primitives/tabs.rs`, come `delete-window`.
Gli altri e i tasti stanno in un modulo nuovo, `tabs.lisp`, dichiarato con
`use-package` in `default-configuration.lisp` come gli altri. I tasti sono
quelli di Emacs, e `C-x t` oggi è libero. Sono comandi di tab normali: nessuno
sa dei progetti.

#ref-table(
  columns: (2.8cm, 5.6cm, 1fr),
  header: ([Tasto], [Comando], [Che cosa fa]),
  [`C-x t 2`], [`tab-new`], [Una tab nuova dopo la scelta, con il buffer corrente, e la sceglie.],
  [`C-x t 0`], [`tab-close`], [Chiude la tab; i buffer restano.],
  [`C-x t 1`], [`tab-close-other`], [Chiude le altre.],
  [`C-x t o`, `C-<tab>`], [`tab-next`], [La tab dopo; con un argomento, N tab dopo.],
  [`C-x t O`, `C-S-<tab>`], [`tab-previous`], [La tab prima.],
  [`C-x t RET`], [`tab-switch`], [Una tab per nome, con il completamento, la più recente per prima; un nome nuovo fa una tab con quel nome.],
  [`C-x t r`], [`tab-rename`], [Un nome nuovo; uno già usato è rifiutato.],
  [`C-x t m`], [`tab-move`], [Sposta la tab di N posti, a sinistra se N è negativo.],
  [`C-x t b`], [`switch-to-buffer-other-tab`], [Un buffer in una tab nuova.],
  [`C-x t f`], [`find-file-other-tab`], [Un file in una tab nuova.],
  [`C-x t d`], [`dired-other-tab`], [Una directory in una tab nuova.],
  [mouse sulla barra], [---], [Il clic sceglie, il tasto centrale chiude, la rotella scorre le tab.],
  [`gt`, `gT` (Vim, Normal)], [`tab-next`, `tab-previous`], [I tasti di Vim; e i comandi Ex `:tabnew`, `:tabclose`, `:tabnext`, `:tabprevious`, con le forme brevi.],
)

`C-<tab>` e `C-S-<tab>` arrivano dalla finestra grafica e dai terminali che li
distinguono; dove non arrivano restano `C-x t o` e `C-x t O`. `tab-bar-show` e
`tab-bar-label-format` sono impostazioni lette dal Rust: la loro docstring sta
in `SETTINGS` e il valore iniziale in `create_global_env`, come vuole
`documentazione.typ`. La pagina nuova è `tabs`.

// ===========================================================================
= Gli agganci nei moduli <agganci>
// ===========================================================================

Perché il modulo dei progetti possa decidere che cosa offre una tab, tre moduli
gli lasciano un aggancio: una variabile che tiene una funzione, nil per
difetto, e con nil il modulo fa ciò che fa oggi. È la forma di
`read-buffer-function` e di `compilation-buffer-name-function` in Emacs.

#ref-table(
  columns: (5.4cm, 2.9cm, 1fr),
  header: ([Aggancio], [Dove], [Che cosa fa]),
  [`listed-buffers-function`, con `(listed-buffer-names)` e `(listed-other-buffer)`], [`base/commands.lisp`], [La funzione dà i buffer da offrire a una persona; nil vuol dire tutti. `listed-buffer-names` la chiama, o dà `all-buffer-names`; `listed-other-buffer` dà il più recente di quelli, secondo `recent-buffer-names`, diverso dal corrente. Li usano `C-x b` (con `C-u`, tutti), `C-x C-b`, il menu Buffers, `capf-buffer-names` e `capf-buffer-words`. Le domande «c'è ancora questo buffer?» restano su `all-buffer-names`.],
  [`eshell-open-function`], [`eshell.lisp`], [`M-x eshell` senza argomento la chiama per prima, senza argomenti; se risponde non nil ha aperto la shell lei, ed `eshell` restituisce la sua risposta.],
  [`compile-run-function`], [`compile.lisp`], [`compile` senza BUFFER la chiama per prima, con il comando; se risponde con il nome di un'uscita ha compilato lei, e `compile` lo restituisce. Chi passa BUFFER, come `project-compile`, non la incontra: nessun giro su se stessi.],
)

`listed-buffer-names` sta nella base, caricata per prima, perché `buffer-list`,
`completion-at-point` e `menus` non dipendono l'uno dall'altro. Il prompt di
`C-x b` oggi rifà la lista dei candidati a ogni tasto; con l'aggancio la chiede
una volta, quando si apre, e a ogni tasto filtra quella (@prestazioni).

// ===========================================================================
= Le tab dei progetti <progetto-tab>
// ===========================================================================

Tutto ciò che segue sta in `project.lisp`. Con `project-tab-mode` spento --- il
default --- il modulo è quello di oggi, e le tab sono solo tab.

== Le variabili <variabili-progetto>

#ref-table(
  columns: (5.6cm, 2.0cm, 1fr),
  header: ([Variabile], [Default], [Effetto]),
  [`project-tab-mode`], [nil], [Con t, `C-x p p` apre il progetto nella sua tab, associata al progetto. Le altre variabili contano solo nelle tab di un progetto, e solo finché questa è t.],
  [`project-tab-buffers`], [t], [In una tab di progetto `C-x b`, `C-x C-b`, il menu Buffers e il completamento offrono solo i buffer del progetto; `C-u C-x b` li offre tutti.],
  [`project-tab-shells`], [t], [In una tab di progetto `M-x eshell` fa ciò che fa `C-x p e`, e `C-c c` ciò che fa `C-x p c`, per il progetto della tab, qualunque sia il buffer corrente: la shell `*NOME-eshell*`, l'uscita `*NOME-compile*`.],
  [`project-tab-results`], [t], [Ogni tab di progetto ha la sua lista per `M-g n`; le tab normali ne condividono una, come oggi.],
  [`project-tab-new-tab`], [`project`], [Che cosa fa `C-x t 2` da una tab di progetto: con `project` un'altra tab dello stesso progetto; con nil una tab normale.],
  [`project-tab-kill-buffers`], [`ask`], [Chiudendo l'ultima tab di un progetto, chiede una volta se chiudere anche i buffer del progetto, come `C-x p k`; con nil non chiede.],
)

Le variabili si leggono a ogni uso: cambiarle con `M-:` o in `init.lisp` ha
effetto subito. Le funzioni degli hook e degli agganci si installano quando il
modulo si carica, e non fanno nulla finché `project-tab-mode` è nil; spento a
metà lavoro, le tab dei progetti tornano tab normali e tengono la loro
associazione, che vale di nuovo quando lo si riaccende.

== Che cosa fa il modulo <modulo-progetto>

- *L'associazione.* Una tab è di un progetto quando ha la sua radice nei dati,
  `(tab-put 'project-root ROOT)`; `(project-tab-root &optional TAB)` la legge.
  Più tab possono essere dello stesso progetto.
- *`C-x p p`.* Con il modo acceso, scelto il progetto: se una tab del progetto
  c'è, la sceglie e il comando finisce; altrimenti fa una tab con il nome del
  progetto (`project-name`, con `<2>` se il nome è già di una tab di un altro
  progetto), la associa, e chiede il comando come oggi (`f`, `g`, `e`, …), che
  gira lì.
- *La radice.* `project-root` senza argomento, dopo la radice forzata, quella
  rivendicata dal buffer e quella della sua directory, risponde per ultimo con
  la radice della tab. In una tab di progetto anche `*scratch*` e `*Help*`
  lavorano per il progetto: `C-x p f` lì cerca i suoi file. Cambia la decisione
  «Nessun progetto corrente» del manuale #manuale("mod-project"), e solo per chi
  accende il modo.
- *I buffer elencati.* Il modulo mette in `listed-buffers-function` una
  funzione che, in una tab di progetto, dà `(project-buffers ROOT)`, e nelle
  altre tab chiama la funzione che c'era prima, se c'era, o dà tutti i buffer.
- *La shell e la compilazione.* Mette in `eshell-open-function` e in
  `compile-run-function` due funzioni che, in una tab di progetto, fanno
  `project-eshell` e `project--compile-at` dentro `project-with-root` della
  radice della tab, e altrove rispondono nil.
- *I risultati.* Su `after-select-tab-hook` salva `(results-buffer)` nei dati
  della tab lasciata, sotto `project-results`, se è di un progetto, o in una
  sua variabile per le tab normali; poi rimette con `set-results-buffer` quella
  della tab arrivata.
- *`C-x t 2`.* Su `after-make-tab-hook`, se `previous-tab` è di un progetto e
  `project-tab-new-tab` è `project`, dà alla tab nuova la stessa radice e le
  cambia nome in quello del progetto con un numero.
- *La chiusura.* Su `before-close-tab-hook`, se `closing-tab` è l'ultima tab
  del suo progetto e `project-tab-kill-buffers` è `ask`, chiede e chiude i
  buffer del progetto come `C-x p k`.

```lisp
(defun project-tab-root (&optional tab)
  "The root of the project TAB, the selected one by default, belongs to."
  (and project-tab-mode (tab-get 'project-root tab)))

(defun project--listed-buffers ()
  "The buffers a tab offers: its project's, in a tab of a project."
  (let ((root (project-tab-root)))
    (cond ((and root project-tab-buffers) (project-buffers root))
          (project--listed-before (funcall project--listed-before))
          (t (all-buffer-names)))))
```

#figure(
  canvas(height: 6.2cm)[
    #lane(1.3cm, 0.1cm, 6.0cm, [utente], w: 2.0cm)
    #lane(5.2cm, 0.1cm, 6.0cm, [`buffer-list`], w: 2.4cm)
    #lane(9.2cm, 0.1cm, 6.0cm, [`project.lisp`], w: 2.6cm)
    #lane(13.4cm, 0.1cm, 6.0cm, [nucleo], w: 2.4cm)

    #msg(1.3cm, 9.2cm, 1.4cm, [`C-x p p`, poi `rsedit`])
    #msg(9.2cm, 13.4cm, 2.0cm, [`tab-new`, `tab-put`])
    #self-msg(9.2cm, 2.35cm, [chiede il comando,\ come oggi])
    #msg(1.3cm, 5.2cm, 3.7cm, [`C-x b`])
    #msg(5.2cm, 9.2cm, 4.3cm, [`listed-buffers-function`])
    #msg(9.2cm, 5.2cm, 4.9cm, [`project-buffers` della tab], dash: "dashed")
    #self-msg(5.2cm, 5.2cm, [offre solo\ quei buffer])
  ],
  caption: [
    Una tab di progetto, tutta nel modulo dei progetti. Il nucleo crea la tab e
    ne conserva i dati; quali buffer offrire lo decide `project.lisp`,
    attraverso l'aggancio che `buffer-list` interroga.
  ],
)

== Le prestazioni <prestazioni>

- *L'uso di ogni giorno non cambia.* L'interprete non è toccato, gli agganci
  sono nil finché nessuno li imposta, e con una tab sola la barra non si
  compone.
- *Il cambio di tab* scambia un albero sotto il lock delle finestre, e succede
  di rado. La storia di una finestra è una lista di sedici nomi, aggiornata a
  ogni `show`; la chiusura di un buffer la scorre una volta per finestra.
- *Elencare i buffer di un progetto* è l'unico punto da guardare.
  `project-buffer-p` costa poche chiamate Lisp per buffer e non va sul disco,
  perché `locate-dominating-file` ricorda le sue risposte. Le precauzioni sono
  tre:
  + la lista si calcola una volta per prompt, quando si apre, come già fa
    `project-switch-to-buffer` con `project--offered-buffers`, e non a ogni
    tasto;
  + `project-buffers` perde un costo quadratico: `project-buffer-p` controlla
    ogni buffer con `(member buffer (all-buffer-names))`, e una variante
    interna per chi scorre già quei nomi non lo rifà;
  + si misura con la suite dell'editor (`PERFORMANCE.md`) con qualche
    centinaio di buffer; se non basta, il modulo tiene la radice di ogni buffer
    nei suoi dati, calcolata quando nasce e quando cambia nome, sempre in Lisp.
    Una primitiva nel nucleo solo se la misura la chiede.
- *Il completamento* legge già tutte le parole di tutti i buffer; scegliere i
  buffer costa meno che leggerli, e in una tab di progetto, con meno buffer, il
  completamento diventa più rapido.

// ===========================================================================
= Ciò che il Lisp vede <superficie>
// ===========================================================================

Dove una funzione prende TAB, TAB è il numero di una tab o il suo nome, e nil,
o assente, è la tab scelta. Le funzioni e i comandi nuovi avranno la loro
pagina, `tabs`; cambiano le pagine `windows`, `buffers`, `searching`,
`completion`, `eshell`, `compile`, `project` e `vim`.

#ref-table(
  columns: (6.4cm, 1fr),
  header: ([Nome], [Che cosa]),
  [`(tab-list &optional RECENT)`, `(selected-tab)`], [i numeri delle tab, nell'ordine della barra o, con RECENT, dalla scelta più di recente; quello della scelta],
  [`(tab-name &optional TAB)`], [il nome],
  [`(tab-new &optional NAME)`], [comando e funzione: una tab nuova, scelta; il suo numero],
  [`(tab-select TAB)`], [sceglie TAB; nil se il cambio è rifiutato],
  [`(tab-close &optional TAB)`], [comando: chiude la tab; i buffer restano],
  [`(tab-rename NAME &optional TAB)`], [comando: un nome nuovo; nil se è già di un'altra tab],
  [`(tab-move N)`], [comando: sposta la tab scelta di N posti],
  [`tab-close-other`, `tab-next`, `tab-previous`, `tab-switch`, `switch-to-buffer-other-tab`, `find-file-other-tab`, `dired-other-tab`], [comandi di `tabs.lisp` (@comandi)],
  [`(tab-put KEY VALUE &optional TAB)`, `(tab-get KEY &optional TAB)`], [i dati di una tab],
  [`after-make-tab-hook`, `after-select-tab-hook`, `before-close-tab-hook`], [gli hook; `previous-tab` e `closing-tab` nominano la tab da cui si viene e quella che si chiude],
  [`tab-bar-show`], [quando si vede la barra: 1, con più di una tab; t sempre; nil mai],
  [`tab-bar-label-format`], [l'etichetta di una tab, con `%n`, `%i`, `%b`],
  [`tab-bar`, `tab-bar-tab`, `tab-bar-tab-inactive`], [le facce della barra],
  [`(recent-buffer-names)`], [i buffer, dal più recente],
  [`(set-results-buffer BUFFER)`], [la lista che `M-g n` percorre],
  [`listed-buffers-function`, `(listed-buffer-names)`, `(listed-other-buffer)`], [quali buffer si offrono a una persona (@agganci)],
  [`eshell-open-function`, `compile-run-function`], [dove vanno `M-x eshell` e `compile` (@agganci)],
  [`project-tab-mode`, `project-tab-buffers`, `project-tab-shells`, `project-tab-results`, `project-tab-new-tab`, `project-tab-kill-buffers`], [le variabili delle tab dei progetti (@variabili-progetto)],
  [`(project-tab-root &optional TAB)`], [la radice del progetto di una tab, o nil],
)

// ===========================================================================
= Le fasi <fasi>
// ===========================================================================

Ogni fase si chiude con i test verdi e lascia un editor che funziona. Ognuna
porta la sua parte della pagina `tabs` e del capitolo del manuale, `<le-tab>`,
come vuole la lista di controllo di `documentazione.typ`. Questo progetto resta
intero fino all'ultima fase, perché le fasi lo leggono: alla fine ciò che vale
ancora è nel manuale, e il progetto si toglie.

// Una riga, una fase: non si spezza tra due pagine.
#set table.cell(breakable: false)
#ref-table(
  columns: (0.7cm, 5.4cm, 4.8cm, 1fr),
  header: ([], [Che cosa], [Come si prova], [Alla fine]),
  [1], [`TabId`, `Tabs`, gli alberi delle tab in `Windows`; creare, scegliere, chiudere; le primitive e i comandi del nucleo, i dati e i tre hook; la storia di ogni finestra in `close_buffer`; `recent-buffer-names`, `set-results-buffer`], [due tab da Lisp: un buffer rinominato o chiuso si aggiorna anche nella tab nascosta; il punto di una finestra nascosta segue le modifiche; il cambio rifiutato con un prompt aperto; `C-x k` con due finestre, ognuna torna al suo; `set-results-buffer` andata e ritorno], [le tab da `M-:`, senza barra],
  [2], [la barra: `ui/tab_bar.rs`, il campo della fotografia, le facce, la TUI e la finestra, il mouse; `tab-bar-show`, `tab-bar-label-format`; `SCREEN_PROTOCOL` 2], [con una tab la fotografia non ha barra, con due sì; t e nil; un clic sceglie; i test della TUI e di `gui/tests.rs`; la barra sul filo, andata e ritorno], [vedere le tab e cliccarle],
  [3], [`tabs.lisp`: i comandi, `C-x t`, `C-<tab>`, Vim; gli agganci in `base/commands.lisp`, `buffer-list`, `completion-at-point`, `menus`, `eshell`, `compile`; la pagina `tabs`], [`guide_tests` per i tasti e le pagine; con un aggancio di prova `C-x b`, `C-x C-b` e il completamento offrono solo i buffer che dà; `eshell` e `compile` con gli agganci impostati e senza], [usare le tab normali; i moduli pronti per i progetti],
  [4], [`project.lisp`: le variabili e ciò che fanno; la variante di `project-buffers` senza costo quadratico; la misura; la chiusura del progetto], [i test di `project` con due progetti in due tab: gli elenchi, la shell, la compilazione, `M-g n`, `C-x t 2`, la chiusura; il modo spento a metà, e le tab tornano normali], [un progetto per tab, per chi lo vuole],
)

La 2 e la 3 chiedono solo la 1, e toccano file diversi: possono andare insieme.
La 4 chiede la 3.

Dopo, e solo se servirà: le tab salvate nella sessione; `previous-buffer` e
`next-buffer` sulla storia delle finestre (@domande).

// ===========================================================================
= Le decisioni <decisioni>
// ===========================================================================

+ *Tab normali nel nucleo, i progetti nel loro modulo.* La prima versione di
  questo progetto faceva di ogni tab un'area di lavoro nel nucleo: una lista di
  buffer per tab, buffer dedicati, una tab di contesto catturata dai lavori di
  sfondo. Era molto nucleo per una politica che ha senso solo con i progetti, e
  toglieva le tab normali. Qui il nucleo dà tab, dati e hook, e il modulo dei
  progetti decide. Scartati: le aree nel nucleo; e un'area comune per le tab
  normali accanto a quelle dei progetti, un concetto in più per riavere
  l'editor di oggi.
+ *A runtime, con variabili.* Ogni comportamento delle tab dei progetti ha la
  sua variabile, letta a ogni uso: si accende e si spegne senza ricaricare
  nulla, e spento il modulo è quello di oggi. Scartato: un modo minore che
  installa e toglie agganci e hook, e che a ogni cambio rischia di lasciarne
  indietro uno.
+ *I buffer di un progetto trovati, non registrati.* Quali buffer offre una tab
  di progetto lo decide `project-buffers`, la stessa regola di `C-x p b`: un
  file del progetto aperto in un'altra tab è del progetto anche lì. Scartato:
  una lista per tab tenuta dal nucleo, stato in più da tenere allineato a ogni
  rinomina e chiusura, che non saprebbe dei file del progetto aperti altrove.
+ *I dati della tab, non variabili della tab.* L'editor non ha variabili locali
  al buffer, e i moduli usano `buffer-put`; per le tab vale lo stesso.
  Scartato: le variabili di contesto nell'interprete, della seconda versione di
  questo progetto. Cambiavano il linguaggio per ogni host, rendevano ambiguo un
  `setq` nella configurazione e davano al Rust due modi di leggere una
  variabile, per uno stato che serve a un modulo solo.
+ *Le finestre delle tab nel nucleo.* Rinominare e chiudere un buffer
  ripuntano già le finestre sotto il loro lock; con gli alberi nascosti accanto
  lo fanno in un passo solo. Scartato: disposizioni di finestre tenute dal
  Lisp, come in `tab-bar.el`: non ci sono primitive per farlo, e resterebbero
  indietro a ogni rinomina o chiusura di un buffer.
+ *La storia per finestra.* Chiuso un buffer, una finestra torna a ciò che
  mostrava, come in Emacs; in una tab di progetto vuol dire un buffer del
  progetto. Scartati: il buffer più recente dell'editor, come oggi, che in una
  tab di progetto può mostrare un buffer di un altro progetto; e una correzione
  del modulo dopo `after-close-hook`, che non raggiunge le finestre delle tab
  nascoste.
+ *Per tutti, senza opzione.* Con una finestra sola la storia dà quasi sempre
  il buffer di oggi; con più finestre ognuna torna al suo, ed è ciò che si
  aspetta chi viene da Emacs. Scartato: un'opzione per il comportamento di
  oggi, una regola in più senza un caso che la chieda.
+ *L'ordine d'uso da una primitiva.* `recent-buffer-names` legge i recenti che
  il nucleo tiene già. Scartato: tenerli in Lisp con gli hook, una copia dello
  stesso fatto che può sbagliare.
+ *I risultati per tab nel modulo.* Con `set-results-buffer` il modulo salva e
  rimette la lista al cambio di tab, solo per le tab dei progetti. Scartato: una
  lista per tab nel nucleo, che le tab normali non vogliono.
+ *Agganci come variabili che tengono una funzione.* `listed-buffers-function`,
  `eshell-open-function` e `compile-run-function` hanno la forma di
  `read-buffer-function` in Emacs, e nil è il comportamento di oggi. Scartati:
  tasti diversi per tab, che le keymap globali non danno; e un modo di
  rimappare i comandi nel nucleo, che non c'è e servirebbe solo qui.
+ *`listed-buffer-names` nella base.* `buffer-list`, `completion-at-point` e
  `menus` lo usano senza dipendere l'uno dall'altro. Scartato: metterlo in
  `buffer-list.lisp`, che legherebbe il completamento a un modulo che si può
  togliere.
+ *`M-x eshell` e `C-c c` come i comandi del progetto.* In una tab di progetto
  fanno ciò che fanno `C-x p e` e `C-x p c` per il progetto della tab. Scartato:
  dare loro solo un nome di buffer, che lascerebbe partire la shell nella
  directory del buffer corrente, `*scratch*` compreso.
+ *`C-x p p` su un progetto con la sua tab la sceglie e basta.* Si torna a un
  lavoro come si cambia tab. Per una tab nuova resta la domanda del comando di
  oggi, perché la tab nuova ha bisogno di qualcosa da mostrare. Scartato:
  chiedere il comando anche quando la tab c'è già.
+ *`C-x t 2` da una tab di progetto, dello stesso progetto, per difetto.*
  Un'altra disposizione dello stesso lavoro è il caso comune; con
  `project-tab-new-tab` nil è una tab normale. Scartato: deciderlo nel nucleo,
  che dei progetti non sa nulla.
+ *Il progetto della tab risponde per ultimo.* `project-root` guarda prima il
  buffer: un file di un altro progetto aperto qui resta di quel progetto. La
  tab dà il suo solo a chi non ne ha uno.
+ *Chiudere una tab non chiude i buffer.* Un buffer può avere modifiche, un
  processo, una copia di recupero; il modulo dei progetti può chiedere, per
  l'ultima tab di un progetto. Scartato: chiuderli sempre, che perderebbe una
  shell al primo `C-x t 0`.
+ *La barra la compone il nucleo.* Diversamente dalla barra dei menu, che ha
  menu veri nella finestra grafica, una barra di tab è una riga di testo con
  delle facce: composta nel nucleo è la stessa nella TUI, nella finestra e nel
  client remoto, e il clic si risolve dove si sa che cosa c'è sotto. Scartato:
  le etichette al front-end, che dovrebbe rifare la disposizione e mandare
  indietro «tab 3» con un metodo nuovo nella superficie pubblica.
+ *La barra solo con più di una tab, per difetto.* Con una tab sola la riga non
  direbbe nulla, e l'editor resta quello di oggi; `tab-bar-show` t la vuole
  sempre, nil mai. È il default di Emacs.
+ *Con un prompt aperto la tab non cambia.* La risposta a un prompt si applica
  dove la domanda è stata fatta, e il prompt, una finestra affiancata in basso,
  andrebbe portato da un albero all'altro.
+ *Le flottanti si chiudono al cambio.* Ognuna ricorda la finestra a cui
  restituire il focus, che è nell'albero che se ne va. Durano un momento --- un
  aiuto al punto, un backtrace --- e riaprirle costa poco.
+ *Gli id non tornano.* Come quelli delle finestre: un numero tenuto da un
  modulo non può finire a nominare una tab nata dopo.
+ *Ogni tab ha un nome.* Serve a `C-x t RET` e al modulo dei progetti, che dà
  alle sue tab il nome del progetto. Scartato: il nome del buffer corrente come
  in Emacs, che cambia a ogni `C-x b`; chi lo preferisce nella barra scrive
  `%b` in `tab-bar-label-format`.
+ *I tasti di Emacs.* `C-x t` è libero, e chi viene da Emacs li conosce; in Vim,
  quelli di Vim.
+ *Le tab non si salvano, per ora.* L'editor non riapre i buffer a un nuovo
  avvio, e riaprire le tab vorrebbe dire riaprire i loro file: è una funzione a
  sé (@domande).

// ===========================================================================
= Domande aperte <domande>
// ===========================================================================

- *Salvare le tab.* I nomi, i dati come la radice del progetto e le
  disposizioni starebbero bene tra i valori tenuti nella sessione; resta da
  decidere se riaprire anche i file.
- *`previous-buffer` e `next-buffer`* (`C-x <left>`, `C-x <right>`) sulla storia
  delle finestre: vengono quasi gratis, con una primitiva che la legga.
- *I buffer non del progetto in una tab di progetto.* `*Help*` o un file di un
  altro progetto, mostrati lì, non sono offerti da `C-x b`: forse il modulo
  dovrebbe offrire anche quelli che le finestre della tab mostrano o hanno
  nella storia.
- *`M-!` in una tab di progetto.* `*Shell Output*` resta uno: un aggancio come
  quello di `compile`, se l'uso lo chiede.
- *Due compilazioni in due progetti.* `compile` segue solo l'ultima, e alla
  partenza cancella le segnalazioni dell'altra; succede già oggi, senza tab. Un
  lettore per uscita in `compile.lisp` è un lavoro a parte.
- *La radice di ogni buffer nei suoi dati*, se la misura dice che elencare i
  buffer di un progetto costa troppo (@prestazioni).
- *Due client sulla stessa sessione* del taglio allo schermo vedono la stessa
  tab scelta. Una tab scelta per client chiederebbe due alberi in vista, cioè
  due frame: da vedere se serve.
