# Änderungen am EM4 Companion

Was hier unter einer Version steht, zeigt der Companion auf der Seite Neuigkeiten. Der Release-Workflow nimmt denselben Abschnitt für GitHub und Discord.

## 2.16.13

### Neu
- Der EM4 Dispatch Hub heißt jetzt EM4 Companion, denn mit Mods, Mehrspieler und Spielstart macht er längst mehr als die Leitstelle. Deine Einstellungen und Anmeldungen bleiben, und auch die Datei heißt weiter `EM4DispatchHub.exe`.
- Im Mehrspieler siehst du, ob ihr dieselbe Mod in derselben Version habt. Ist deine älter, bringt dich ein Knopf zum Update. Dafür brauchen beide Seiten diese Version des Companions.
- „Problem melden“ auf der Seite Spiel legt Logs, Versionen und Grafikeinstellungen in eine Datei, die du in Discord ziehen kannst. Spielernamen, IP-Adressen und Codes nimmt der Companion vorher heraus.
- Discord kann anzeigen, welche Mod du spielst und wie viele in deiner Runde sind. Wenn du hostest, geht auch ein Knopf „Mitspielen“ in deinem Profil. Beides ist aus, bis du es auf der Seite Spiel einschaltest.

### Verbessert
- Steam zählt deine Spielzeit jetzt auch, wenn du über den Companion spielst. Dafür muss Steam laufen. Fragt Windows bei dir vor jedem Start nach Adminrechten, trag zuerst auf der Seite Spiel den XP-Modus ein.
- Windows-Firewall und Browser fragen jetzt nach „EM4 Companion“. Bei manchen stand dort noch der alte Name „aublst-adapter“.

## 2.16.12

### Neu
- Auf der Seite Mehrspieler spielt ihr zusammen, ohne dass jemand einen Port freigibt. Der Host klickt auf „Sitzung hosten“ und verschickt den Link oder Code. Die anderen verbinden sich damit im Hub und finden das Spiel in EM4 unter LAN, sonst über Direkt-IP mit 127.0.0.1. Alle brauchen diese Version, und der Hub muss offen bleiben. Klappt ein Beitritt nicht, steht auf der Seite, woran es lag.
- Die Exe ist jetzt signiert, Windows kennt also den Herausgeber. In der ersten Zeit kann SmartScreen beim Start trotzdem noch warnen.
- EM4 startet aus dem Hub ohne Administratorrechte, wenn du in den Spielordner schreiben darfst. Den XP-Modus, den viele für EM4 eingestellt haben, ersetzt der Hub beim Start durch Einstellungen, die keine Rechte verlangen. An deinen Windows-Einstellungen ändert er nichts.
- Auf der Seite Spiel gibt es die Karte „Start ohne Adminabfrage“. Ein Klick trägt den XP-Modus so in Windows ein, dass EM4 auch über Steam oder die Verknüpfung ohne Administratorrechte startet. „Zurücknehmen“ stellt deine vorige Einstellung wieder her.
- Unter Spiel gibt es bei der Anzeige jetzt „Randloses Fenster“: EM4 füllt den Bildschirm, und du wechselst ohne Umschalten zu anderen Fenstern. Der Hub muss dabei offen sein, minimiert reicht.
- Passt die installierte Elbstadt-GUI nicht mehr zur gewählten Mod, zeigt der Hub neben „Spiel starten“ den Knopf „GUI-Update“. Auf der Seite Spiel steht dann „GUI veraltet“, und „Elbstadt-GUI aktualisieren“ tauscht sie aus.

### Verbessert
- Updates installiert der Hub nur noch direkt beim Start von selbst. Findet er später eins, zeigt er oben den Knopf „Hub-Update“ und wartet auf dich.
- Beim Anfordern eines Codes friert das Fenster nicht mehr ein, wenn der Server langsam antwortet.
- Stürzt das Spiel mit einer Beta ab, stehen im Absturz-Log wieder der Grund und der Speicherverbrauch. In 2.16.10 war das entfernt.
- Beim Veröffentlichen einer Mod bleibt ein Ordner samt Inhalt draußen, wenn darin eine leere Datei `.hubdontupload` liegt. Dateien direkt im Ordner `Scripts` gehen auch nicht mehr mit.

## 2.16.10

### Entfernt
- Der Hub misst bei einer Beta nicht mehr, wie viel Speicher das Spiel belegt, und fragt Windows nach einem Absturz nicht mehr nach dem Grund. Das Log vom letzten Absturz sichert er weiter.

### Verbessert
- Die Exe sagt Windows jetzt selbst, dass der Hub keine Administratorrechte braucht und für Windows 10 und 11 gemacht ist.

## 2.16.9

### Verbessert
- Windows Defender hat die Versionen 2.16.6 und 2.16.7 bei einigen gelöscht. Nach allem, was wir geprüft haben, war das ein Fehlalarm. Auch diese Version melden Microsoft und Trapmine auf VirusTotal, die übrigen 67 Scanner nicht.
- Startet ein Update nicht, kehrt der Hub zur vorherigen Version zurück und läuft weiter.
- Ab dieser Version prüft der Hub vor jedem Update, ob die Datei vollständig ist und wirklich von uns kommt.
- Einstellungen liegen jetzt in `%LOCALAPPDATA%\EM4 Dispatch Hub\Einstellungen.json` statt in der Registry. Was du eingestellt hast, übernimmt der Hub. Anmeldung und Schlüssel bleiben in der Anmeldeinformationsverwaltung von Windows.

## 2.16.7

### Neu
- Fenster mit Leitstelle, Wachmonitor oder Handbuch haben einen Vollbildmodus: F11 drücken oder den Knopf in der Titelleiste nehmen. Die Leiste kommt zurück, wenn du die Maus an den oberen Rand schiebst.

## 2.16.6

### Behoben
- Läuft EM4 bei dir als Administrator, musst du den Hub nicht mehr selbst als Administrator starten. Windows fragt beim Klick auf "Spiel starten" nur noch für das Spiel nach.

## 2.16.5

### Verbessert
- Der Server schickt die Dateien einer Mod jetzt gepackt. Beim Installieren zeigt der Hub, wie viel davon entpackt ist und wie viel er wirklich geladen hat. Elbstadt 0.6.0 braucht so etwa 300 statt 800 MB.
- Fehlt AUBMP oder passen einzelne Dateien daraus nicht, lädt der Hub sie mit herunter, sofern die Version das erlaubt. Liegt AUBMP im Ordner Mods, nimmt er weiter dessen Dateien.
- Nach einer Installation oder einem Update meldet der Hub dem Server, welche Version es war. Gezählt wird nur je Tag, ohne Namen und ohne Kennung.
- Beim Veröffentlichen setzt der Hub die Versionsnummer in den Namen der Mod ein und schaltet den Entwickler-Schalter von Elbstadt aus. Der eigene Arbeitsordner bleibt, wie er ist.
- Beim Veröffentlichen steht neben dem Vergleich mit AUBMP, was sich seit der letzten Version geändert hat.

## 2.16.4

### Neu
- Hast du eine Beta installiert und das Spiel stürzt ab, ergänzt der Hub das Absturz-Log: mit welchem Fehler EM4 endete, was Windows dazu vermerkt hat und wie viel Speicher das Spiel über die Zeit belegte. Der Hub muss dafür offen sein, minimiert reicht.

### Verbessert
- Beim Veröffentlichen einer Mod bleiben die Sicherungsordner von Texture Studio draußen.

## 2.16.3

### Verbessert
- Über Knöpfen, Auswahllisten und Kästchen zum Ankreuzen wird der Mauszeiger zur Hand.
- Die Discord-Links führen jetzt zu discord.gg/elbmp.

## 2.16.2

### Neu
- Die Elbstadt-GUI bringt jetzt die ganze Oberfläche mit: Melder statt Disponent, die Knöpfe und Symbole und dazu die Ladeleiste unten. Den GUI-Installer von AUBMP braucht es dafür nicht mehr. Dabei ist sie ab der nächsten Version von Elbstadt.
- Vor dem Installieren sichert der Hub, was im Spiel liegt. Beim Deinstallieren kommt genau das zurück, auch die GUI von Auenburg.

### Verbessert
- Grün wird die Anzeige erst, wenn alle Dateien der Elbstadt-GUI im Spiel liegen.
- Bringt ein Update von Elbstadt eine neuere GUI mit, setzt der Hub sie gleich mit ein.

## 2.16.1

### Verbessert
- Auf der Seite Spiel ist die Anzeige der GUI nur noch bei der Elbstadt-GUI grün. Liegt stattdessen die von Auenburg im Spiel, steht dort gelb "Veraltete GUI installiert". Rot heißt "Keine GUI installiert".
- Ein Knopf installiert und deinstalliert die Elbstadt-GUI, sobald eine installierte Version von Elbstadt sie mitbringt. Der Knopf für den GUI-Installer von AUBMP entfällt.
- In den Eigenschaften der Datei EM4DispatchHub.exe stehen jetzt der richtige Name und der Herausgeber.

## 2.16.0

### Neu
- Die Seite Neuigkeiten zeigt auch, was sich an der Leitstelle geändert hat.
- Elbstadt-GUI: Die Ladeleiste sitzt unten, unter dem Bild. Der Hub setzt sie beim Installieren mit ein, wenn der Haken gesetzt ist. Auf der Seite Spiel lässt sie sich einsetzen und entfernen. Andere Mods sehen aus wie vorher.
- Ist Elbstadt gewählt und die Elbstadt-GUI fehlt, weist der Hub unten in der Leiste darauf hin.
- Die Leiste links lässt sich einklappen, dann zeigt sie nur die Icons. Der Hub merkt sich das.
- Schnee, Feuerwerk und die anderen Effekte zur Jahreszeit lassen sich auf der Seite Spiel unter "Hub" ausschalten.

### Verbessert
- Elbstadt hat neue Bilder zur Abenddämmerung, mit den aktuellen Fahrzeugen.
- Die Mod kommt jetzt von download.elbmp.de. Ist die Adresse nicht erreichbar, lädt der Hub wie bisher von dl.aublst.de.
- Viele Texte im Hub sind kürzer und klarer.
- Der GUI-Installer von AUBMP lässt sich auf der Seite Spiel starten. Den Pfad zum Ordner Data kopiert der Hub vorher in die Zwischenablage.
- Der Hub zeigt vor einem Update die genaue Downloadgröße. Er vergleicht dafür deine installierten Dateien mit der neuen Version.
- Neue Fortschrittsbalken beim Installieren, Aktualisieren und Veröffentlichen. Du siehst den aktuellen Schritt, die Menge und den Anteil in Prozent.

### Behoben
- Der Schnee hat den Hub auf manchen Rechnern ruckeln lassen. Kommt ein Rechner nicht mit, bleibt das Bild nach ein paar Sekunden stehen. Während das Spiel läuft, bewegt sich nichts mehr.
- Auch die Wartekreise und die Fortschrittsbalken haben den ganzen Hub ständig neu gezeichnet. Sie brauchen jetzt weniger Leistung und stehen auf langsamen Rechnern still.

## 2.15.0

### Neu
- Fensterprofile: Stell Leitstelle und Alarmmonitor hin, wie du sie brauchst, und speichere das auf der Seite Leitstelle als Profil. "Öffnen" schließt die offenen Fenster und stellt die aus dem Profil wieder an ihren Platz, auch auf mehreren Bildschirmen.
- Bist du nicht mit dem Spiel verbunden, fragt der Hub beim Öffnen eines Profils einmal nach dem Code vom Host. Er gilt für alle Fenster und wird nicht im Profil gespeichert.
- Der Alarmmonitor hat einen eigenen Knopf auf der Seite Leitstelle.
- Zu Weihnachten liegt Schnee im Hub, an Silvester und Neujahr gibt es Feuerwerk. Auch am Valentinstag, zu Ostern und an Halloween sieht er anders aus.

## 2.14.0

### Neu
- Leitstelle und Handbuch öffnen in eigenen Fenstern des Hubs statt im Browser. Du kannst mehrere Leitstellenfenster nebeneinander öffnen, der Hub merkt sich Größe und Position.
- Sprechwünsche kommen als Windows-Meldung mit den Knöpfen "Sprechaufforderung" und "Erledigt". So antwortest du, ohne das Spiel zu verlassen.
- Die Fensterleiste der Leitstelle zeigt den Status von Spiel und Verbindung und färbt sich danach.
- "Leitstelle öffnen" geht auch ohne eigenen Code.

### Verbessert
- Der Hub hat eine eigene Fensterleiste und lässt sich maximieren.
- Die Kanäle heißen jetzt Stable und Beta. Deine Auswahl bleibt erhalten.
- Wer Mods veröffentlichen darf, findet dafür nach der Anmeldung mit Discord eine eigene Seite im Hub.

### Behoben
- Das Update des Hubs klappt auch, wenn noch ein Fenster der alten Version offen ist.

## 2.13.0

### Neu
- Die Seite Neuigkeiten ist neu aufgebaut: nach Monaten sortiert, filterbar nach Submod und Hub, mit Kennzeichnung, was neu und was installiert ist.
- Die Änderungen am Hub stehen jetzt auf Deutsch da, auch rückwirkend bis Version 2.0.0.
- Elbstadt hat ein neues Titelbild, neue Bilder in der Beschreibung und einen neuen Text.

### Verbessert
- In der Seitenleiste steht die Version des Submods als farbige Marke unter dem Namen: grün ist aktuell, gelb heißt Update, grau ist nicht installiert.
- Oben rechts steht, wie es um die Leitstelle steht und was als Nächstes dran ist. Ein Klick darauf öffnet die Seite Leitstelle.
- Abschnitte in den Änderungen haben eigene Symbole und sind leichter zu überfliegen.
- Hinweise und Meldungen im Hub sind kürzer und klarer.

## 2.12.0

### Neu
- Der Hub heißt jetzt EM4 Dispatch Hub. Seine Exe benennt er beim ersten Start selbst um.
- Der Submod heißt jetzt Elbstadt. Sein Ordner zieht beim ersten Update um, geladen wird nur, was sich geändert hat.
- Jede Mod vom Server hat ihre eigene Seite mit Bild, Beschreibung und Änderungen.
- Neben "Spiel starten" wechselst du die Mod. Leitstelle und Spiel stellen sich dabei zusammen um.

## 2.11.2

### Behoben
- Der Leitstellenmodus startet auch in AUBMP, wenn die Config des Submods gewählt ist.
- Der Hub merkt sich seine Config getrennt von der `EmLst.exe` aus AUBMP.

## 2.11.1

### Behoben
- Alarme gehen nicht mehr verloren, wenn das Spiel genau in dem Moment liest, in dem der Hub schreibt.

## 2.11.0

### Neu
- Stürzt das Spiel während einer Sitzung ab, schickt der Hub die letzten 2 MB des Spiel-Logs an den Betreiber. Spielernamen, Benutzerpfade und IP-Adressen nimmt er vorher heraus.

## 2.10.0

### Verbessert
- Testversionen, die Stabil übersprungen hat, stehen jetzt mit ihrem Kanal in der Liste der Änderungen.

## 2.9.0

### Neu
- Eine neue Mod-Version wird in drei Schritten veröffentlicht: prüfen, beschreiben, hochladen.

### Verbessert
- Hub und Leitstelle tauschen ihre Daten in einer Anfrage aus, vorher waren es mehrere. Bei einem Serverfehler behält der Hub die Daten und schickt sie später.

## 2.8.1

### Behoben
- Neue Fahrzeuge kommen in der Leitstelle an, ohne dass du den Hub neu startest. Er liest die Config bei jedem neuen Code noch einmal.

## 2.8.0

### Neu
- Anmeldung mit Discord: Mit der passenden Rolle siehst du private Kanäle ohne Zugangscode.

### Behoben
- Das Fenster zum Veröffentlichen lässt sich scrollen, wenn es nicht ganz auf den Bildschirm passt.

## 2.7.0

### Neu
- Die Seiten stehen jetzt links in einer Leiste.
- Neue Seite Neuigkeiten mit den Änderungen am Submod und am Hub.
- Änderungen können Abschnitte, Aufzählungen und fette Stellen haben.

## 2.6.6

### Behoben
- Debug-Kopien von EM4 und Reste von Werkzeugen landen nicht mehr in veröffentlichten Mods.

## 2.6.5

### Neu
- Der Hub prüft, ob die GUI von AUBMP installiert ist.
- Neue Versionen des Hubs werden im Discord angekündigt.

## 2.6.4

### Neu
- Neues Hintergrundbild und ein Knopf zum Discord.

## 2.6.3

### Behoben
- Hält ein anderes Programm den alten Submod-Ordner offen, installiert der Hub den Submod frisch in den neuen.

## 2.6.2

### Behoben
- Lange Statuszeilen brechen um und laufen nicht mehr aus dem Fenster.

## 2.6.1

### Behoben
- Der Submod-Ordner lässt sich auch umbenennen, wenn der Hub selbst darin liegt.

## 2.6.0

### Neu
- Der Submod heißt jetzt Auenburg+ und liegt in `Mods\AUBPlus`. Der alte Ordner zieht beim Update um, geladen wird nur, was sich geändert hat.

## 2.5.0

### Neu
- Startet eine Runde in einer anderen Mod als der gewählten, wechselt der Hub zu deren Config und holt einen neuen Code.

### Behoben
- Ein Update erneuert auch die Config der Leitstelle. Deine Serveradresse bleibt dabei stehen.

## 2.4.2

### Verbessert
- Der Ordner, aus dem veröffentlicht wird, und der Ordner beim Spieler sind getrennt einstellbar.

## 2.4.1

### Verbessert
- Unter Verbindung steht, zu welcher Mod die gewählte Config gehört.

### Behoben
- Der automatische Wechsel der Config aus 2.4.0 ist wieder raus, er erkannte die laufende Mod nicht sicher.

## 2.4.0

### Neu
- Startet eine Runde in einer anderen Mod, wechselt der Hub zu deren Config.

### Behoben
- Log-Dateien von Programmen aus AUBMP blockieren die Installation nicht mehr mit "AUBMP passt nicht".

## 2.3.0

### Neu
- Die Submod-Seite zeigt die Änderungen der letzten fünf Versionen und markiert, welche dir noch fehlen.

## 2.2.2

### Behoben
- Der Text in Fortschrittsbalken ist lesbar.
- Der Hinweis zum Speicher-Patch läuft nicht mehr unter den Knopf.

## 2.2.1

### Behoben
- Der Zeitpunkt der letzten Update-Suche steht im Tooltip und ragt nicht mehr über den Rand.

## 2.2.0

### Neu
- Der Hub sucht alle 15 Minuten nach Updates für sich und den Submod.
- Die Submod-Seite zeigt, wie viele Versionen du zurückliegst.

## 2.1.2

### Behoben
- Die Installation klappt auch, wenn in AUBMP die Datei `e4mod.key` fehlt.

## 2.1.1

### Verbessert
- Passt AUBMP nicht zum Submod, nennt der Hub bis zu fünf der betroffenen Dateien.

## 2.1.0

### Neu
- Menü neben "Spiel starten": Submod starten, reparieren oder das Spiel von Steam prüfen lassen.
- Detailstufen für Grafik, Texturen und Objekte sind im Hub einstellbar.
- Nach einem Absturz hebt der Hub das Log des Spiels auf.

## 2.0.0

### Neu
- Aus dem Adapter wird der Hub, mit eigenen Seiten für Leitstelle, Submod und Spiel.
- Der Hub installiert, aktualisiert und repariert den Submod.
- Auflösung, Schatten und Lautstärken von EM4 lassen sich im Hub ändern.
