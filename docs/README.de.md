[English](../README.md) | [Русский](README.ru.md) | [Español](README.es.md) | [Deutsch](README.de.md)

# Stolz · Teamboard

**Plane deine Aufgaben und schließe sie fristgerecht ab.**

Stolz ist ein Kanban-Board für Teams. Der Name verweist auf Andrej Stolz aus Iwan Gontscharows Roman *Oblomow*. Sein Tatendrang bildet den Gegenpol zu Oblomows Trägheit und steht für die Idee der Anwendung.

Alle Teammitglieder öffnen dasselbe Board aus einem freigegebenen Ordner. Die Benutzeroberfläche ist auf Deutsch, Englisch, Russisch und Spanisch verfügbar. Eine fertige Version kann ohne Rust-Installation gestartet werden.

## Installation und erster Start

Baue die Anwendung nach der Anleitung unten und kopiere die ausführbare Datei in einen freigegebenen SMB-Ordner. Unter Windows ist ein funktionierender OpenGL-Treiber erforderlich. Unter Linux werden X11 oder XWayland, OpenGL sowie ein Dateisystem mit rechnerübergreifenden Dateisperren und Unterstützung für Hardlinks benötigt.

1. Die Teamleitung startet die Anwendung zuerst, gibt ihren Namen ein und wählt einen geheimen Anmeldecode. **Generieren** erstellt einen zufälligen Code. Bewahre ihn auf, bevor du fortfährst. Die Anwendung erstellt die verschlüsselte Datei `users.txt` neben der ausführbaren Datei.
2. Falls `users.txt` fehlt und in der Freigabe Daten eines früheren Boards liegen, fragt die Anwendung vor dem Löschen alter Karten und Kommentare nach einer Bestätigung. Ist die Benutzerdatei beschädigt oder nicht lesbar, erscheint eine Fehlermeldung.
3. Die Teamleitung öffnet **Benutzer**, fügt die Teammitglieder hinzu, wählt deren Rollen und vergibt jeweils einen eindeutigen geheimen Anmeldecode. Gib jedem Mitglied seinen Code. Im selben Fenster lassen sich Name, Rolle und Code ändern oder ein Konto löschen. Nach einer Änderung melden sich die Betroffenen mit dem neuen Code an.
4. Alle Teammitglieder starten die Anwendung aus demselben Ordner und geben den erhaltenen Code ein. Ein zusätzliches Passwort ist nicht erforderlich. Das Board und die Benutzerliste werden etwa alle vier Sekunden aktualisiert. **Aktualisieren** ruft den aktuellen Stand sofort ab.

Die Anwendung hasht geheime Anmeldecodes mit Argon2id und einem Salt und verschlüsselt Namen und Rollen mit XChaCha20-Poly1305. Gespeicherte Codes lassen sich in der Anwendung nicht anzeigen. Bei Verlust vergibt die Teamleitung einen neuen Code. Zur Wiederherstellung des Leitungszugangs ist der geheime Code oder eine andere Teamleitung mit gültigem Zugang erforderlich.

Richte die Berechtigungen für den freigegebenen Ordner ein. Die Teamleitung benötigt das Recht, `users.txt` im Stammordner der Freigabe zu erstellen und zu ersetzen. Alle anderen benötigen Lesezugriff auf `users.txt` sowie Lese- und Schreibzugriff auf `kanban.lock`. Gib dem Team Schreibrechte für `board-data/`. Die Benutzerdatei darf nur die Teamleitung ändern oder löschen. Bei der Einrichtung benötigt sie außerdem das Recht, `board-data/` zu erstellen und beim Zurücksetzen das alte Journal zu löschen.

### Wechsel von einer älteren Version

Schließe die alte Anwendung auf allen Rechnern, sichere `users.txt` und `board-data/` und ersetze dann die ausführbare Datei. Findet die neue Version eine alte unverschlüsselte `users.txt`, fragt sie nach einem geheimen Anmeldecode für die Teamleitung. Stimmt der Name genau mit einer einzigen früheren Teamleitung überein, wird dieses Konto übernommen. Karten, Kommentare und Zuweisungen bleiben erhalten. Vergib nach der Einrichtung unter **Benutzer** neue geheime Codes für die bisherigen Teammitglieder.

## Einstellungen

Das Zahnrad öffnet die Einstellungen auf dem Anmeldebildschirm und auf dem Board. Dort kannst du das helle oder dunkle Design, Dracula Edition oder Alucard Edition und anschließend die Sprache wählen. Deutsch, Englisch, Russisch und Spanisch stehen zur Verfügung. Änderungen gelten sofort und werden im Benutzerprofil des Rechners gespeichert. Unten stehen Entwickler, GitHub-Link, Version und Lizenz.

## Mit Aufgaben arbeiten

| Aktion | Teamleitung | Assistenz der Teamleitung | Entwickler |
| --- | --- | --- | --- |
| Karte erstellen | Ja | | |
| Karte zuweisen | Beliebiges Teammitglied | Eine freie Idee einem Entwickler zuweisen oder eine Karte zwischen Entwicklern umverteilen | |
| Karte zwischen benachbarten Arbeitsspalten verschieben | Ja | Ja | Nur eigene Karten |
| Karte nach der Prüfung abschließen oder zurück in die Prüfung verschieben | Ja | Ja | |
| Kommentar hinzufügen | Ja | Ja | Ja |
| Ideen oder erledigte Aufgaben archivieren, wiederherstellen oder löschen | Ja | Ja | |

Vor der ersten Nutzung alle Clients auf Version 1.1 aktualisieren. Ältere Versionen können die neuen Ereignisse nicht lesen. Wiederhergestellte Karten kehren mit allen Daten in ihre ursprüngliche Spalte zurück. Das Löschen erfordert eine Bestätigung und lässt frühere Journaleinträge bestehen.

Die Spalten folgen der Reihenfolge **Ideen → Zugewiesen → In Arbeit → In Prüfung → Abgeschlossen**. Eine Karte ohne zuständige Person beginnt in **Ideen**. Bei der ersten Zuweisung wechselt sie zu **Zugewiesen**. Verschiebe eine Karte mit den Schaltflächen in der Karte oder ziehe sie in eine benachbarte Spalte. Klicke auf eine Karte, um sie zu öffnen. Titel und Beschreibung werden beim Erstellen festgelegt. Ergänzungen kommen in die Kommentare. Die Suche umfasst Nummer, Titel, Beschreibung und zuständige Person. **Meine Aufgaben** zeigt die Karten des aktuell angemeldeten Benutzers.

### Aufgaben in Version 1.2

Vor der ersten Blockierung oder Checkliste alle Clients auf 1.2 aktualisieren. Der Verlauf zeigt auch ältere Einträge aus dem Journal, die neuesten zuerst.

Suche, eigene Aufgaben und blockierte Karten lassen sich mit Fristen für offene Aufgaben kombinieren. Die Woche läuft von Montag bis Sonntag. Die Suche erfasst auch Checklisten und Gründe für Blockierungen.

Teamleitung, Assistenz und die zugewiesene Person können offene Aufgaben mit Begründung blockieren, freigeben und die Checkliste bearbeiten. Blockierte Karten bleiben in ihrer Spalte. Das Board zeigt den Fortschritt. „Bewegung reduzieren“ deaktiviert Schneefall, Fensterübergänge und die Bewegung der Anmeldeschaltfläche.

## Kalender und Erinnerungen

Die Teamleitung kann beim Erstellen einer Aufgabe ein Fälligkeitsdatum im Format `TT.MM.JJJJ` eingeben oder es später in der Karte ändern. Aufgaben mit Fälligkeitsdatum erscheinen im Kalender. **Anstehende Ereignisse** neben dem Schriftzug zeigt die Termine deiner offenen Aufgaben und deine noch nicht erledigten persönlichen und gemeinsamen Erinnerungen. Ereignisse für heute haben einen hellroten Hintergrund. Die Liste lässt sich scrollen. Ein Klick öffnet die Karte oder den entsprechenden Kalendertag.

Öffne **Kalender**, wähle einen Tag und gib eine Ortszeit und einen Text ein, um eine Erinnerung anzulegen. Teamleitung und Assistenz können einen Empfänger auswählen oder eine Erinnerung für alle erstellen. Entwickler können Erinnerungen für sich selbst erstellen. Alle sehen ihre eigenen und die gemeinsamen Erinnerungen. Sobald eine Erinnerung fällig ist, erscheint sie auf dem Board. **Erledigt** gilt nur für den angemeldeten Benutzer. Persönliche Erinnerungen können vom Empfänger und gemeinsame vom Ersteller gelöscht werden.

Aktualisiere die Anwendung für alle Benutzer eines gemeinsamen Boards, bevor ihr den Kalender verwendet. Diese Version liest Journaleinträge zu Fälligkeitsterminen und Erinnerungen.

## Zusammenarbeit und Sicherung

In `board-data/` liegt das Journal des Boards. Jede Änderung an einer Karte oder Erinnerung wird als separate JSON-Datei gespeichert. Vor dem Schreiben sperrt die Anwendung den Schreibzugriff, liest neue Journaleinträge und prüft Zugriff und aktuellen Zustand erneut. Hat jemand die Karte in der Zwischenzeit geändert, meldet die Oberfläche einen Konflikt. Öffne die aktualisierte Karte und versuche es erneut. Kommentare werden unabhängig von anderen Änderungen an der Karte gespeichert.

Verwendet eine erreichbare SMB-Freigabe mit funktionierenden Dateisperren. Offlinekopien und über Dateisynchronisierung abgeglichene Ordner führen eigene Journalkopien. Schließt die Anwendung auf allen Rechnern und sichert `users.txt` und den gesamten Ordner `board-data/`. Alternativ könnt ihr eine Momentaufnahme auf dem Dateiserver erstellen. Der Server muss während des Schreibens erreichbar bleiben.

Der geheime Anmeldecode ermöglicht den Zugriff mit der Identität seines Inhabers. Teammitglieder mit direktem Schreibzugriff auf `board-data/` können das Journal manuell ändern oder löschen. Verwaltet den Zugriff auf freigegebene Ordner über Windows oder den Dateiserver.

Auf einem lokalen Dateisystem wurden Rollenberechtigungen, die Wiederherstellung des Boards aus dem Journal, konkurrierende Änderungen und das gleichzeitige Speichern von 64 Kommentaren durch vier Prozesse getestet. Startet zur Prüfung eurer SMB-Freigabe die Anwendung auf zwei Rechnern, fügt gleichzeitig Kommentare zur selben Karte hinzu und prüft nach dem Aktualisieren, ob beide sichtbar sind.

## Aus dem Quellcode bauen

Installiere Rust 1.89 oder neuer und führe diese Befehle im Stammverzeichnis des Repositorys aus.

```sh
cargo build --release --locked
cargo test --locked
```

Die ausführbare Datei erscheint in `target/release`. Sie heißt unter Linux `kanban-board` und unter Windows `kanban-board.exe`. Kopiere sie zur Installation in den freigegebenen Ordner. Die Anwendung sucht `users.txt` und `board-data/` neben der ausführbaren Datei.

Starte zum Testen der Linux-Version aus dem Stammverzeichnis des Repositorys diesen Befehl.

```sh
./target/release/kanban-board
```

Starte unter Windows `target\release\kanban-board.exe`. Falls die Benutzerdatei neben der ausführbaren Datei fehlt, folge den Schritten für den ersten Start.

Nach dem ersten Download der Abhängigkeiten kann der Build mit `--offline` ausgeführt werden. Die Anwendung arbeitet mit Dateien im freigegebenen Ordner und kontaktiert keine externen Dienste.

## Aufbau des Repositorys

- `src/` enthält den Anwendungscode und die Tests.
- `Cargo.toml` und `Cargo.lock` definieren den Build und legen die Versionen der Abhängigkeiten fest.
- `third-party/` enthält Hinweise und Lizenzen für Drittanbieterkomponenten.

Git ignoriert `users.txt`, die Arbeitsdateien und Journale der Freigabe, den Build-Ordner `target/` sowie die fertigen Dateien `Kanban.exe` und `kanban-linux` im Stammverzeichnis des Repositorys.

## Lizenz

Stolz Kanban steht unter der [GNU Affero General Public License v3.0](../LICENSE) (`AGPL-3.0-only`).
