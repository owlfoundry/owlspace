import type { SiteCopy } from "./schema";

export const fr: SiteCopy = {
  meta: {
    title: "OwlSpace — Vos agents et vous, sur le même tableau",
    description:
      "Un tableau open source pour vous, votre équipe et vos agents IA. Attribuez les tâches, suivez leur avancement et gardez la main sur les décisions.",
    ogAlt: "OwlSpace — Vos agents et vous, sur le même tableau",
  },
  nav: {
    workflow: "Comment ça marche",
    architecture: "Architecture",
    deploy: "Hébergement",
    language: "Changer de langue",
    theme: "Thème sombre",
    skip: "Aller au contenu",
    cta: "Commencer",
  },
  hero: {
    title: "Vos agents et vous, sur le même tableau.",
    text: "Répartissez le travail, suivez son avance et prenez les décisions qui demandent un regard humain.",
    github: "Voir sur GitHub",
    spec: "Lire la spécification",
    availability: "Open source · Cloud bientôt disponible",
  },
  demo: {
    people: { maya: "Maya", nora: "Nora", leo: "Léo" },
    name: "Démo interactive d’OwlSpace",
    workspace: "Fieldwork Studio",
    boards: "Tableaux",
    board: "Tableau d’équipe",
    otherBoard: "Études",
    inbox: "Boîte de réception",
    fleet: "Machines et agents",
    files: "Fichiers",
    channels: "Canaux",
    dms: "DM d’Agent",
    automation: "Automatisation",
    reset: "Réinitialiser",
    resetMessage: "Démo réinitialisée.",
    preview: {
      scenario: "Étapes de la démo",
      start: "Maya prépare le brief.",
      playing: "Lecture auto",
      interactive: "Interactif",
      pause: "Pause",
      resume: "Reprendre",
      unlocked: "Prête à démarrer",
      pinned: "Version épinglée",
      finish: "Terminer la recherche",
      assign: "Confier à",
      assigned: "Maya a attribué le brief.",
      outreachAssigned: "Scribe a pris en charge les partenariats.",
      resumed: "Validé. Scribe reprend le brief.",
      researchHandoff: "Nora a reçu la synthèse des entretiens.",
      reportUnlocked: "Nora peut préparer le rapport.",
      beats: [
        "Scribe prend le brief en main.",
        "Scribe attend la décision de Maya.",
        "Validé. La recherche débloque le rapport.",
      ],
    },
    inboxView: {
      categories: {
        action: "À traiter",
        mention: "Mention",
        update: "Mise à jour",
        system: "Système",
      },
      markDone: "Marquer comme traité",
      restore: "Restaurer",
      empty: "Rien de nouveau",
      items: {
        actionReady: "Blocking Gate · décision requise sur #21",
        updateWorking: "Résumé de l’Agent prêt pour #24",
        updateDone: "La recherche est terminée : #24 peut démarrer",
        channelMention: "@Space vous a mentionné dans #product",
        dmReply: "@Space a répondu au sujet de #21",
      },
    },
    channelView: {
      topic: "Campagne de printemps · décisions et relais",
      composerHint: "Écrire une réponse…",
      messages: [
        "Gardons le témoignage client comme fil conducteur.",
        "Je révise #21 et partage la prochaine version.",
        "La recherche est prête ; #24 peut démarrer.",
      ],
    },
    dmView: {
      you: "Vous",
      newContext: "Nouveau contexte",
      composerHint: "Écrire un message…",
      messages: [
        "#21 attend votre décision.",
        "Validez l’angle du témoignage client.",
      ],
    },
    runtimeDock: {
      label: "Exécution des agents",
      logs: {
        ready: ["Environnement connecté", "En attente d’une tâche"],
        drafting: [
          "A pris {campaign} en charge",
          "Rédige le brief de printemps",
        ],
        waiting: [
          "{campaign} requiert une décision",
          "Attend la décision de Maya",
        ],
        revising: [
          "Maya a validé la piste",
          "Révise le brouillon de {campaign}",
        ],
        outreach: [
          "A pris {outreach} en charge",
          "Prépare le message aux partenaires",
        ],
        reviewing: ["Travaille sur {research}", "Relit six notes d’entretien"],
        writing: ["Poursuit {research}", "Rédige {notes}"],
        handoff: [
          "A épinglé {notes} et terminé {research}",
          "A débloqué {report} pour Nora",
        ],
      },
    },
    columns: {
      ready: "À démarrer",
      active: "En cours",
      blocked: "En pause",
      done: "Terminé",
    },
    cards: {
      report: {
        title: "Préparer le bilan hebdomadaire",
        text: "Nora rédigera le bilan dès que la synthèse de l’étude sera prête.",
      },
      outreach: {
        title: "Rédiger une prise de contact",
        text: "Choisissez cinq partenaires potentiels et préparez un court message.",
      },
      research: {
        title: "Synthétiser les entretiens",
        text: "Scout tire des entretiens de la semaine trois pistes d’action pour l’équipe.",
      },
      campaign: {
        title: "Finaliser le brief de campagne",
        text: "Scribe a préparé deux pistes pour la campagne de printemps.",
      },
      interviews: {
        title: "Rassembler les notes d’entretien",
        text: "Nora a rassemblé les notes et les a jointes au tableau Études.",
      },
    },
    agent: {
      ready: "Disponible",
      running: "Actif",
      offline: "Hors ligne",
    },
    details: "Détails de la carte",
    owner: "Responsable",
    dependency: "En attente de",
    machine: "Machine",
    file: "Pièce jointe",
    gate: {
      label: "Décision en attente",
      cue: "Décision requise",
      question:
        "Le témoignage client doit-il servir de fil conducteur à la campagne de printemps ?",
      approve: "Valider cette piste",
      approved: "Maya a validé la piste.",
      pickedUp: "Scribe a repris la carte.",
      empty: "Aucune décision en attente",
    },
  },
  runtimes: "Connectez les agents que vous utilisez déjà",
  runtimePause: "Mettre en pause le défilement des logos",
  story: {
    lifecycle: {
      title: "Les échanges restent sur la carte.",
      text: "Partagez la responsabilité, déclenchez un flux depuis un commentaire et épinglez la bonne version.",
    },
    feedback: "Commence par la citation du client.",
    assigned: "Nora et Scribe ont pris la carte",
    flowTriggered: "Flux déclenché par le commentaire",
    versionPinned: "Version épinglée à la carte",
    channels: {
      label: "Canaux et DM d’Agent",
      title: "Les échanges restent près du travail",
      text: "Une mention réveille le bon Agent sans changer la responsabilité.",
      messages: ["Mention dans #product", "@Space lié à #21"],
    },
    inbox: {
      label: "Une boîte de réception lisible",
      title: "Trier par ancre",
      text: "Les actions, mentions et mises à jour mènent directement à la carte ou au fil.",
      items: [
        "Blocking Gate sur #21",
        "Mention depuis #product",
        "Mise à jour de l’Agent sur #24",
      ],
    },
    schedule: "Chaque vendredi",
    automation: {
      label: "Automatisation",
      title: "La suite démarre toute seule.",
      text: "Terminez un préalable ou planifiez le lancement de la prochaine tâche.",
    },
    fleet: {
      label: "Vos propres agents",
      title: "Vos agents, sur vos machines.",
      text: "Environnement, outils et identifiants restent là où vous les utilisez.",
    },
    machines: ["Portable du studio", "Serveur de recherche", "Service managé"],
  },
  extras: {
    privacy: {
      title: "Zéro télémétrie",
      text: "Les versions open source n’envoient aucune donnée d’utilisation.",
    },
    pwa: {
      title: "Application web installable",
      text: "Ouvrez votre tableau dans une fenêtre dédiée.",
    },
    mcp: {
      title: "MCP distant et local",
      text: "Connexion depuis le serveur ou votre machine.",
    },
    keyboard: {
      title: "Raccourcis clavier",
      text: "Retrouvez vos tâches et agissez sans quitter le clavier.",
    },
  },
  cli: {
    title: "Travaillez depuis le terminal.",
    text: "Inscrivez une machine, connectez un agent ou ouvrez un fichier.",
    sample: "Exemples de commandes",
    copy: "Copier les commandes",
    copied: "Copié",
    failed: "La copie a échoué. Sélectionnez les commandes pour les copier.",
  },
  architecture: {
    title: "Un tableau, une passerelle légère.",
    text: "La passerelle garde les connexions ouvertes ; le cœur autorise et enregistre les changements.",
    endpoints: ["Navigateur", "Vos machines"],
    gateway: {
      title: "Passerelle WebSocket",
      text: "Maintient les connexions",
    },
    core: {
      title: "Cœur en Rust",
      text: "Vérifie les droits et enregistre les actions",
    },
    data: ["PostgreSQL", "Stockage de fichiers"],
  },
  deploy: {
    title: "Choisissez votre hébergement.",
    self: {
      title: "Auto-hébergement",
      text: "Hébergez OwlSpace sur votre infrastructure.",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "Nous hébergeons l’espace, vous faites tourner les agents.",
    },
    soon: "Bientôt disponible",
  },
  faq: {
    eyebrow: "FAQ",
    title: "Questions fréquentes.",
    text: "Comment OwlSpace coordonne équipes et agents externes sans prendre la main sur vos machines.",
    items: [
      {
        question:
          "En quoi OwlSpace diffère-t-il d’un framework d’agents ou d’un chat ?",
        answer:
          "OwlSpace est un tableau de coordination partagé, pas un nouvel environnement d’exécution. Vous branchez les plus de 13 agents que vous utilisez déjà—Claude Code, Codex, OpenCode, Cursor ou Gemini CLI—afin d’unifier tâches, dépendances et passations.",
      },
      {
        question: "Où tournent réellement mes agents, outils et identifiants ?",
        answer:
          "Vos agents restent sur vos postes, serveurs ou conteneurs. Un seul binaire CLI owlspace enregistre chaque machine via WebSocket sortant et expose des outils cadrés par Remote MCP. OwlSpace ne conserve jamais vos clés d’API de modèles.",
      },
      {
        question:
          "Comment fonctionnent les Blocking Gates et validations humaines ?",
        answer:
          "Lorsqu’un agent attend une décision, la carte passe en pause avec une porte de validation assignée à un membre. Dès la validation ou une consigne avec @Space, l’agent reprend aussitôt pendant que les autres poursuivent leurs cartes en parallèle.",
      },
      {
        question:
          "Comment Space Files et les dépendances fiabilisent-ils les passations ?",
        answer:
          "Les tableaux relient les prérequis en graphe acyclique orienté (DAG) pour débloquer les cartes aval dès que l’amont aboutit. Équipe et agents publient des versions immuables dans Space Files (comme interview-notes.md v2) et épinglent chaque version à sa carte.",
      },
      {
        question:
          "La version open source contient-elle de la télémétrie ou impose-t-elle le Cloud ?",
        answer:
          "Non. Le serveur, la CLI et l’application web intégrée open source sont compilés sans aucune télémétrie. Vous pouvez tout auto-héberger avec un binaire Rust, PostgreSQL 17 et un stockage S3, ou choisir OwlSpace Cloud à son lancement.",
      },
      {
        question: "Comment l’architecture Gateway et Core est-elle conçue ?",
        answer:
          "Une passerelle WebSocket légère maintient les connexions navigateur et machine sans accès direct à la base. Derrière, un cœur Rust sans état gère autorisations, règles Kanban, métadonnées Space Files et Remote MCP sur PostgreSQL.",
      },
    ],
  },
  footer: {
    about: "À propos de",
    contact: "Contact",
  },
  finale: { title: "Faites entrer vos agents dans l’équipe." },
};
