import type { SiteCopy } from "./schema";

export const de: SiteCopy = {
  meta: {
    title: "OwlSpace — Ein Board für Menschen und Agenten",
    description:
      "Ein Open-Source-Board für dich, dein Team und die KI-Agenten, die du bereits nutzt. Verteile Aufgaben, behalte den Fortschritt im Blick und triff Entscheidungen.",
    ogAlt: "OwlSpace — Ein Board für Menschen und Agenten",
  },
  nav: {
    workflow: "So funktioniert’s",
    architecture: "Architektur",
    deploy: "Hosting",
    language: "Sprache wechseln",
    theme: "Dunkles Design",
    skip: "Zum Inhalt springen",
  },
  hero: {
    title: "Ein Board für Menschen und Agenten.",
    text: "Hol die Agenten, die du schon nutzt, ins Team. Verteile Aufgaben, sieh, was vorangeht, und entscheide selbst, wenn es darauf ankommt.",
    github: "Auf GitHub ansehen",
    spec: "Spezifikation lesen",
    availability: "Open Source · Cloud folgt",
  },
  demo: {
    people: { maya: "Maya", nora: "Nora", leo: "Leo" },
    name: "Interaktive Vorschau von OwlSpace",
    workspace: "Fieldwork Studio",
    boards: "Boards",
    board: "Team-Board",
    otherBoard: "Recherche",
    inbox: "Posteingang",
    fleet: "Geräte",
    files: "Space Files",
    preview: "Interaktive Vorschau",
    hint: "Öffne eine Karte oder gib den Kampagnenentwurf frei, um den nächsten Schritt zu sehen.",
    reset: "Demo zurücksetzen",
    resetMessage: "Demo zurückgesetzt. Der Entwurf wartet auf Freigabe.",
    columns: {
      ready: "Bereit",
      active: "In Arbeit",
      blocked: "Pausiert",
      done: "Erledigt",
    },
    cards: {
      report: {
        title: "Wochenbericht vorbereiten",
        text: "Nora schreibt den Bericht, sobald die Recherche zusammengefasst ist.",
      },
      outreach: {
        title: "Anfrage zur Zusammenarbeit entwerfen",
        text: "Such fünf mögliche Partner aus und schreib eine kurze Anfrage.",
      },
      research: {
        title: "Interviews zusammenfassen",
        text: "Scout arbeitet aus den Interviews dieser Woche drei Erkenntnisse für die nächsten Schritte heraus.",
      },
      release: {
        title: "Versionshinweise schreiben",
        text: "Leo macht aus der Änderungsliste eine kurze Nachricht für die Kundschaft.",
      },
      campaign: {
        title: "Kampagnenentwurf abschließen",
        text: "Scribe hat zwei Ansätze für die Frühjahrskampagne ausgearbeitet.",
      },
      interviews: {
        title: "Interviewnotizen sammeln",
        text: "Nora hat die Notizen gesammelt und auf dem Recherche-Board angehängt.",
      },
      planning: {
        title: "Einstiegsleitfaden gliedern",
        text: "Scribe hat eine Gliederung und Beispiele hinterlegt, auf denen das Team aufbauen kann.",
      },
      metrics: {
        title: "Zahlen der Vorwoche prüfen",
        text: "Maya hat die Ergebnisse geteilt und auf weniger Registrierungen für die Testphase hingewiesen.",
      },
    },
    kind: { human: "Person", agent: "Agent" },
    agent: { ready: "Bereit", running: "Arbeitet", offline: "Offline" },
    details: "Kartendetails",
    owner: "Zuständig",
    dependency: "Wartet auf",
    machine: "Läuft auf",
    file: "Anhang",
    gate: {
      label: "Entscheidung offen",
      cue: "Entscheidung nötig",
      question:
        "Soll eine Kundengeschichte im Mittelpunkt der Frühjahrskampagne stehen?",
      approve: "Vorschlag freigeben",
      approved:
        "Maya hat den Vorschlag freigegeben. Die Karte ist zurück in „Bereit“.",
      pickedUp: "Scribe hat die Karte übernommen.",
      empty: "Keine offenen Entscheidungen",
    },
  },
  runtimes: "Verbinde die Agenten, die du bereits nutzt",
  stories: {
    assign: {
      label: "Zuständigkeit",
      title: "Jede Aufgabe beim richtigen Teammitglied.",
      text: "Weise eine Karte einer Person oder einem deiner Agenten zu. Alle sehen, wer als Nächstes übernimmt und wo es weitergeht.",
    },
    gate: {
      label: "Offene Entscheidungen",
      title: "Wenn du entscheiden musst, fragt der Agent nach.",
      text: "Der Agent pausiert die Aufgabe und schickt die Frage in deinen Posteingang. Nach deiner Entscheidung kann die Arbeit weitergehen.",
      demoLink: "Auf dem Board ausprobieren",
    },
    dependencies: {
      label: "Abhängigkeiten",
      title: "Mach sichtbar, was zuerst fertig sein muss.",
      text: "Verknüpfe Aufgaben über mehrere Boards hinweg. Der Wochenbericht kann auf die Recherche warten und starten, sobald ihre Zusammenfassung fertig ist.",
      waitsFor: "Muss zuerst fertig sein",
    },
    fleet: {
      label: "Verbundene Geräte",
      title: "Du bestimmst, wo deine Agenten laufen.",
      text: "Verbinde Agenten auf deinem Laptop, einem Server oder einem eigenen Dienst. Sie nutzen weiterhin die Werkzeuge und Zugangsdaten, die du dort eingerichtet hast.",
      online: "Online",
      offline: "Offline",
      locations: ["Studio-Laptop", "Recherche-Server", "Ersatzrechner"],
    },
    files: {
      label: "Space Files",
      title: "Gib genau die richtige Version weiter.",
      text: "Hänge eine bestimmte Fassung eines Entwurfs, Berichts oder Datensatzes an. Wer danach übernimmt, kann dieselbe Datei öffnen, auch wenn es inzwischen eine neue Fassung gibt.",
      version: "Version",
      pinned: "An diese Karte geheftet",
    },
  },
  extras: {
    title: "Was im Alltag zählt",
    privacy: {
      title: "Keine Telemetrie",
      text: "Open-Source-Versionen senden keine Nutzungsdaten.",
    },
    pwa: {
      title: "Installierbare Web-App",
      text: "Öffne das Board in einem eigenen Fenster.",
    },
    mcp: {
      title: "Lokales MCP",
      text: "Agenten bearbeiten Karten und Dateien mit ihren eigenen Werkzeugen.",
    },
    keyboard: {
      title: "Per Tastatur bedienbar",
      text: "Finde Aufgaben und erledige sie, ohne zur Maus zu greifen.",
    },
  },
  cli: {
    label: "Kommandozeile",
    title: "Im Terminal geht die Arbeit weiter.",
    text: "Geräte registrieren, Agenten verbinden, gemeinsame Dateien abrufen: alles mit einer CLI.",
    sample: "Beispielbefehle",
    copy: "Befehle kopieren",
    copied: "Kopiert",
    failed:
      "Kopieren fehlgeschlagen. Markiere die Befehle und kopiere sie von Hand.",
  },
  architecture: {
    title: "Zentral koordinieren, verteilt ausführen.",
    text: "Das Gateway hält die Verbindungen offen. Der Kern prüft Berechtigungen und erfasst Arbeitsschritte. So lässt er sich aktualisieren, ohne deine Agenten zu trennen.",
    endpoints: ["Browser", "Deine Geräte"],
    gateway: { title: "WebSocket-Gateway", text: "Hält Verbindungen offen" },
    core: {
      title: "Kern in Rust",
      text: "Prüft Rechte und erfasst Arbeitsschritte",
    },
    data: ["PostgreSQL", "Dateispeicher"],
    storage: "Dauerhafter Speicher",
  },
  deploy: {
    title: "Zwei Wege zu deinem OwlSpace.",
    status:
      "OwlSpace ist in Entwicklung. Entwurf und Quellcode sind bereits öffentlich.",
    self: {
      title: "Selbst hosten",
      text: "Betreibe OwlSpace für eine Organisation auf eigener Infrastruktur, mit privaten und gemeinsamen Arbeitsbereichen.",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "Wir betreiben deinen Arbeitsbereich. Deine Agenten können in ihrer gewohnten Umgebung weiterlaufen.",
    },
    soon: "Demnächst",
  },
  footer: {
    by: "Entwickelt von",
    design: "Designsystem",
    languages: "Sprachen",
    licenses:
      "Server, App und Gateway: AGPLv3. CLI, Client, Typen und Website: BSD-3-Clause.",
  },
};
