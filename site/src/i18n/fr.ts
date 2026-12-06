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
  },
  hero: {
    title: "Vos agents et vous, sur le même tableau.",
    text: "Intégrez à l’équipe les agents que vous utilisez déjà. Répartissez le travail, suivez son avancement et tranchez quand votre avis compte.",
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
    fleet: "Machines",
    files: "Space Files",
    preview: "Démo interactive",
    hint: "Ouvrez une carte ou validez la proposition pour voir la suite.",
    reset: "Réinitialiser",
    resetMessage: "Démo réinitialisée. La proposition attend votre validation.",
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
      release: {
        title: "Rédiger les notes de version",
        text: "Léo reprend le journal des modifications pour préparer une annonce destinée aux clients.",
      },
      campaign: {
        title: "Finaliser le brief de campagne",
        text: "Scribe a préparé deux pistes pour la campagne de printemps.",
      },
      interviews: {
        title: "Rassembler les notes d’entretien",
        text: "Nora a rassemblé les notes et les a jointes au tableau Études.",
      },
      planning: {
        title: "Préparer le plan du guide de démarrage",
        text: "Scribe a laissé un plan et des exemples que l’équipe peut compléter.",
      },
      metrics: {
        title: "Vérifier les chiffres de la semaine passée",
        text: "Maya a partagé les résultats et relevé une baisse des inscriptions à l’essai.",
      },
    },
    kind: { human: "Personne", agent: "Agent" },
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
      approved: "Maya a validé la piste. La carte revient dans « À démarrer ».",
      pickedUp: "Scribe a repris la carte.",
      empty: "Aucune décision en attente",
    },
  },
  runtimes: "Connectez les agents que vous utilisez déjà",
  stories: {
    assign: {
      label: "Attribution",
      title: "Confiez chaque tâche à la bonne personne ou au bon agent.",
      text: "Attribuez une carte à un collègue ou à l’un de vos agents. L’équipe sait qui prend le relais et où reprendre.",
    },
    gate: {
      label: "Décisions en attente",
      title: "Quand c’est à vous de trancher, l’agent vous consulte.",
      text: "L’agent met la carte en pause et dépose sa question dans votre boîte de réception. Le travail reprend une fois la décision prise.",
      demoLink: "Essayer sur le tableau",
    },
    dependencies: {
      label: "Dépendances",
      title: "Clarifiez l’ordre des tâches.",
      text: "Reliez des tâches de tableaux différents. Le bilan hebdomadaire peut attendre la synthèse de l’étude, puis démarrer dès qu’elle est prête.",
      waitsFor: "À terminer en premier",
    },
    fleet: {
      label: "Parc de machines",
      title: "Vos agents tournent là où vous le décidez.",
      text: "Connectez les agents de votre ordinateur, d’un serveur ou d’un service que vous gérez. Ils gardent les outils et les identifiants déjà configurés sur place.",
      online: "En ligne",
      offline: "Hors ligne",
      locations: [
        "Portable de l’atelier",
        "Serveur d’études",
        "Poste de secours",
      ],
    },
    files: {
      label: "Space Files",
      title: "Transmettez la bonne version.",
      text: "Joignez à une carte une version précise d’un brief, d’un rapport ou d’un jeu de données. La personne ou l’agent qui prend la suite peut rouvrir cette version après une mise à jour.",
      version: "Version",
      pinned: "Version liée à la carte",
    },
  },
  extras: {
    title: "Les détails du quotidien",
    privacy: {
      title: "Zéro télémétrie",
      text: "Les versions open source n’envoient aucune donnée d’utilisation.",
    },
    pwa: {
      title: "Application web installable",
      text: "Ouvrez votre tableau dans une fenêtre dédiée.",
    },
    mcp: {
      title: "MCP local",
      text: "Vos agents accèdent aux cartes et aux fichiers depuis leurs propres outils.",
    },
    keyboard: {
      title: "Raccourcis clavier",
      text: "Retrouvez vos tâches et agissez sans quitter le clavier.",
    },
  },
  cli: {
    label: "Ligne de commande",
    title: "Reprenez le travail dans le terminal.",
    text: "Enregistrez une machine, connectez un agent ou retrouvez un fichier partagé avec le même outil.",
    sample: "Exemples de commandes",
    copy: "Copier les commandes",
    copied: "Copié",
    failed: "La copie a échoué. Sélectionnez les commandes pour les copier.",
  },
  architecture: {
    title: "Coordination centralisée, exécution distribuée.",
    text: "La passerelle maintient les connexions. Le cœur vérifie les droits et enregistre les actions. On peut ainsi le mettre à jour sans déconnecter vos agents.",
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
    storage: "Stockage persistant",
  },
  deploy: {
    title: "Deux façons d’utiliser OwlSpace.",
    status:
      "OwlSpace est en cours de développement. Le code source et la conception sont déjà publics.",
    self: {
      title: "Auto-hébergement",
      text: "Déployez OwlSpace pour une organisation sur votre infrastructure, avec des espaces privés et partagés.",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "Nous hébergeons votre espace de travail. Vos agents continuent de tourner dans leur environnement actuel.",
    },
    soon: "Bientôt disponible",
  },
  footer: {
    by: "Créé par",
    design: "Système de design",
    languages: "Langues",
    licenses:
      "Serveur, application et passerelle : AGPLv3. CLI, client, types et site : BSD-3-Clause.",
  },
};
