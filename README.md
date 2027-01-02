# EM4 Companion

Bis 2.16.12 hieß er EM4 Dispatch Hub. Datei, Einstellungsordner und `em4hub://` behalten den alten Namen: Ältere Versionen suchen ihr Update als `EM4DispatchHub.exe`.

Läuft auf dem Rechner mit Emergency 4 und verbindet das Spiel mit der Leitstelle [EM4Dispatch](https://github.com/elbmp/EM4Dispatch). Der Adapter liest, was die Mod in die `logfile.txt` des Spiels schreibt (Fahrzeuge, Einsätze, Krankenhäuser, Funkmeldungen), schickt es an den Server und schreibt die Befehle der Leitstelle in die Sync-Datei, die die Mod liest.

Der Companion ist aus dem [EMLstAdapter](https://github.com/Floko122/EMLstAdapter) von [Floko122](https://github.com/Floko122) hervorgegangen, die Leitstelle aus [EMDispatch](https://github.com/Floko122/EMDispatch), ebenfalls von Floko122. Danke dafür! Wer Floko unterstützen möchte, kann das auf [Ko-fi](https://ko-fi.com/Floko122) tun.

Eine einzelne `EM4DispatchHub.exe`, ohne .NET und ohne Installation. Bis v2.11.2 hieß sie `AUBPlusHub.exe`, bis v2.5.0 `AUBLstHub.exe`, bis v1.6.1 `AUBLstAdapter.exe`, bis v1.3.0 `emlst-adapter.exe`. Liegt sie noch unter einem dieser Namen, benennt sie sich beim Start selbst um, außer neben ihr liegt schon eine `EM4DispatchHub.exe`.

Der Companion installiert und aktualisiert auch den Submod Elbstadt (bis 0.5.7 "Auenburg+", bis 0.1.9 "AUBMP Hypax Submod"). Sein Ordner heißt jetzt `Mods\ELBMP`. Ein vom Companion installierter alter Ordner wird beim ersten Update dorthin umbenannt, geladen wird nur, was sich geändert hat.

## Mit der eigenen Mod ausliefern

1. `EM4DispatchHub.exe` aus dem [neuesten Release](../../releases/latest) laden.
2. `example_config.cfg` als `config.cfg` neben die Exe legen und ausfüllen:
   - `mod_id` (oben und in `request_data`): die ID, unter der das Kartenbild der Mod beim Server liegt.
   - `map_bounds`: bei einer vollen Freeplay-Karte so lassen.
   - `server_path`: die API des Servers, z. B. `https://example.org/backend/api.php`. Meldet der Server dort die Adapter-API v1 (AUBLst ab November 2026), spricht der Adapter `adapter.php/v1` daneben an und schickt den Sitzungscode im Header statt in URL und Body. Andere Server bekommen weiter die `api.php?action=`-Aufrufe.
   - `sync_path`: die Datei, in die der Adapter Befehle schreibt, relativ zum Spielordner. Ohne Angabe `input.txt`.
   - `initial_data` (optional): wird direkt nach dem Verbinden einmal an `sync` geschickt.
3. Beides zusammen mit der Mod ausliefern.

## Benutzen

Beim ersten Start sucht der Adapter den Spielordner selbst: zuerst in den Ordnern über der Exe (so liefert eine Mod ihn aus), dann in allen Steam-Bibliotheken, dann in der Standardinstallation. Die Config nimmt er von neben der Exe, sonst aus `Mods`, aber nur eine, deren `mod_id` wie ihr Mod-Ordner heißt, denn unter diesem Namen startet das Spiel die Mod. Passen mehrere gleich gut, wählt man selbst.

Links stehen die Seiten: Leitstelle, Mehrspieler, eine Seite je Submod, Zugänge, Neuigkeiten und Spiel.

- **Leitstelle:** optional eine PIN eintragen und "Code anfordern" drücken, ab dann läuft die Verbindung. "Leitstelle öffnen" geht auch ohne eigenen Code, dann fragt sie nach dem vom Host. Sie erscheint in einem eigenen Fenster des Companions, das sich Größe und Platz merkt; weitere Ansichten und der Alarmmonitor bekommen je ein eigenes. "Im Browser" gibt es weiterhin, ohne WebView2 öffnet sich immer der Browser. Ein Klick auf den Code kopiert ihn, der Link lässt sich ebenfalls kopieren. Darunter steht der Weg der Daten vom Server über Spiel und Mod bis zu den Befehlen, samt dem nächsten Schritt. Das Log zeigt die Meldungen des Companions, nur die Probleme oder die rohen Zeilen aus der `logfile.txt` des Spiels.
- **Mehrspieler:** zusammen spielen ohne Portfreigabe. Der Host verschickt einen Einladungslink oder Code, die anderen verbinden sich damit im Companion und finden das Spiel in EM4 unter LAN, sonst per Direkt-IP mit `127.0.0.1`. Die Daten gehen verschlüsselt von Companion zu Companion ([iroh](https://www.iroh.computer)), wenn es direkt nicht geht über das Relay `relay.elbmp.de`. Alle brauchen dafür den Companion, und er muss offen bleiben. Beide Seiten sagen sich, welche Mod in welcher Version gewählt ist, und der Companion warnt, wenn das nicht zusammenpasst.
- **Submod:** Beschreibung, installieren, aktualisieren, reparieren, spielen, Kanal wählen und die Änderungen aller Versionen.
- **Zugänge:** private Kanäle per Code oder Discord freischalten.
- **Neuigkeiten:** was sich in den Submods und im Companion geändert hat, nach Monaten und filterbar.
- **Spiel:** Spielordner, Config, Grafik und Ton, Steam-Prüfung, Logs, Problembericht und Discord-Status.

Unten neben "Spiel starten" steht, welche Mod gerade gilt. Ein Klick wechselt zu der anderen, hinter dem Pfeil stehen alle Mods mit einer Leitstellen-Config. Der Wechsel stellt Leitstelle und Spielstart zusammen um. Läuft eine Sitzung, fragt der Companion vorher nach und holt danach einen neuen Code. "Spiel starten" startet `Em4.exe` (bei der Deluxe-Version `Em4Deluxe.exe`) mit dieser Mod.

Befehle der Leitstelle holt der Adapter jede Sekunde ab, aber nur, solange `Em4.exe` oder `Em4Deluxe.exe` läuft und die Mod sich in dieser Runde gemeldet hat. Hat gerade keine Leitstelle die Sitzung offen, sagt AUBLst ihm, dass alle fünf Sekunden reichen. Antwortet der Server nicht, fragt er ebenfalls nur alle fünf Sekunden. Was die Leitstelle schickt, während das Spiel zu ist, bleibt auf dem Server liegen und kommt nach dem nächsten Spielstart an. Lehnt der Server dieselben Spieldaten fünfmal ab, verwirft der Adapter sie und schreibt sie ins `error.log`, damit spätere Meldungen wieder durchkommen.

Beim Start schaut der Adapter, ob es auf GitHub ein neueres Release gibt, und lädt es im Hintergrund. Ist keine Sitzung offen, tauscht er seine Exe aus und startet neu; läuft gerade eine, wartet er bis zum Trennen. Config, Spielordner und Einstellungen bleiben dabei, wie sie sind. Wer noch v1.3.0 oder älter hat, holt sich die neue Exe einmal von Hand.

Fehler stehen im Log des Fensters und in `error.log` neben der Exe.

Solange eine Sitzung läuft, schickt der Adapter das Log des Fensters alle fünf Sekunden an den Server (`adapter_log`), dazu jedes Mal, ob das Spiel läuft, ob die Mod in einer Runde ist und seine Version. Daraus zeigt die Leitstelle in der Kopfzeile, ob Befehle gerade im Spiel ankommen können. Der Betreiber kann es dort 24 Stunden lang in der Betreiberansicht nachlesen, nach einem Absturz des Spiels 14 Tage. Vorher ersetzt der Adapter das Benutzerprofil in Pfaden (etwa `C:\Users\Name`) durch `~` und IP-Adressen durch `<IP>`. PIN, Spielernamen und die Zeilen aus der `logfile.txt` gehen dabei nicht mit, abgelehnte Spieldaten stehen nur im `error.log`. Ist der Server nicht erreichbar, hält der Adapter bis zu 500 Einträge zurück und versucht es später noch einmal.

Stürzt das Spiel ab, legt der Adapter dessen Log als `absturz-logfile.txt` neben die Exe. Läuft gerade eine Sitzung, schickt er außerdem die letzten 2 MB davon an den Server (`crash_log`), wo der Betreiber sie 14 Tage lang herunterladen kann. Benutzerprofile und IP-Adressen ersetzt er vorher wie oben, die Zeilen mit den Spielernamen lässt er weg.

"Problem melden" schreibt `Problembericht.txt` in den Einstellungsordner und öffnet ihn. Darin stehen Versionen, Grafikeinstellungen und das Ende der Logs. Benutzerprofile, IP-Adressen, der eigene Spielername, der Windows-Name und Codes sind ersetzt. Der Companion verschickt die Datei nicht.

Der Discord-Status ist aus, bis man ihn einschaltet. Er geht nur an das Discord auf demselben Rechner: Mod, Version, Beginn und beim Host die Zahl der Spieler. Der Knopf "Mitspielen" hat einen eigenen Schalter, denn mit ihm steht der Einladungslink im Profil.

Wer bisher den C#-Adapter benutzt hat, muss nichts neu einstellen: Spielordner und Config übernimmt der Companion beim ersten Start aus dessen Registry-Schlüssel (`HKCU\Software\EMLst`). Danach stehen die Einstellungen in `%LOCALAPPDATA%\EM4 Dispatch Hub\Einstellungen.json`. Die Config merkt er sich getrennt, damit `EmLst.exe` aus AUBMP bei seiner eigenen bleibt.

## Seiten der Submods

Jede Mod aus dem Katalog des Servers (`mods/catalog`) bekommt eine eigene Seite, ohne neue Companion-Version. Was dort steht, kommt aus dem optionalen Objekt `about` der Mod. Jedes Feld darf fehlen, für Elbstadt springt dann ein eingebauter Text ein.

```json
"about": {
  "title": "Elbstadt",
  "tagline": "Zwei Ufer. Eine Stadt.",
  "text": "Worum es geht, in zwei, drei Sätzen.",
  "color": "#00897b",
  "icon_url": "https://…", "logo_url": "https://…", "banner_url": "https://…",
  "images": ["https://…"],
  "features": [{ "title": "Eigene Leitstelle", "text": "Karte, Funk und Einsätze im Browser" }],
  "links": [{ "label": "Handbuch", "url": "https://…" }]
}
```

Bilder sind PNG oder JPEG bis 8 MB und nur über https. In den Hinweisen zu einer Version zeigt der Companion eine Zeile `![Beschreibung](https://…)` als Bild.

## Entwickeln

```
cargo test
cargo run
```

`src/adapter.rs` enthält Logdatei, Sync-Datei und die Abfragen an den Server, `src/main.rs` das Fenster (egui), `src/dispatch.rs` die Seite Leitstelle, `src/multiplayer.rs` die Seite Mehrspieler, `src/tunnel.rs` die Verbindung von Companion zu Companion, `src/invite.rs` die Einladungslinks (`em4hub://mitspielen/<Code>`), `src/submod.rs` alles aus dem Katalog, `src/switch.rs` den Wechsel der Mod, `src/web.rs` die Fenster für Leitstelle und Handbuch (`--window <Adresse>`), `src/desk.rs` die Fensterprofile, `src/season.rs` den Schmuck zu Weihnachten, Neujahr, Valentinstag, Ostern und Halloween (`--date 2026-10-31` zeigt einen anderen Tag) und `src/publish.rs` die Seite Veröffentlichen. Die sehen nur Discord-Konten mit Betreiberrechten; `--publish` öffnet sie auch ohne, dann geht es mit dem Betreiberschlüssel. Bilder und Logo von Elbstadt liegen in `assets/elbstadt` und lassen sich dort austauschen. Ein Tag `v*` baut die Exe und hängt sie an ein Release, mit SHA-256 in den Release-Notes. Was sich geändert hat, steht vorher unter der Versionsnummer in `CHANGELOG.md`, auf Deutsch und für Spieler geschrieben. Companion, GitHub und Discord zeigen diesen Abschnitt; fehlt er, bricht der Build ab. Vorher prüft VirusTotal die Exe (Secret `VT_API_KEY`, API-Schlüssel eines VirusTotal-Kontos). Meldet Microsoft etwas oder fehlt das Ergebnis, bleibt die Version ein Entwurf. Der Workflow baut die Exe und wartet dann auf die Freigabe der Umgebung `signing`. Danach signiert er sie für Windows mit dem Certum-Zertifikat (Secrets `CERTUM_EMAIL` und `CERTUM_SEED` in dieser Umgebung), `.github/certum.ps1` bricht ab, wenn eins fehlt oder Windows die Signatur nicht annimmt. Gibt es beide Secrets nicht, signiert man vor der Freigabe am eigenen PC: SimplySign Desktop verbinden und `powershell -File .github/sign.ps1 <Version>` starten. Der Workflow nimmt die Datei nur, wenn sie bis auf die Signatur seinem Build gleicht. Erst danach kommt die Signatur für die Updates mit dem Secret `UPDATE_KEY` (Ed25519), die der Companion vor jedem Update mit `assets/update-key.pem` prüft. Aus welchem Commit eine Exe stammt, zeigt `gh attestation verify EM4DispatchHub.exe -R elbmp/EM4Companion`. Geht etwas schief oder meldet ein anderer Scanner die Exe, legt der Workflow ein Issue an.

Zum Bauen braucht es `rc.exe` aus dem Windows SDK, das der Exe ihr Symbol gibt (`assets/logo.ico`, Vorlage `assets/logo.svg`).

## Credits und Lizenz

Originalprojekt: [EMLstAdapter](https://github.com/Floko122/EMLstAdapter) von [Floko122](https://github.com/Floko122), in C# geschrieben. Lizenz Apache 2.0 wie dort, siehe [LICENSE](LICENSE). Die Icons sind [Phosphor Icons](https://phosphoricons.com) (MIT, siehe `assets/Phosphor-LICENSE.txt`).
