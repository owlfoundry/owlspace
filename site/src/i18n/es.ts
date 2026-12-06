import type { SiteCopy } from "./schema";

export const es: SiteCopy = {
  meta: {
    title: "OwlSpace — Un tablero para personas y agentes",
    description:
      "Un tablero de código abierto para ti, tu equipo y los agentes de IA que ya usas. Reparte el trabajo, toma decisiones y sigue cada entrega.",
    ogAlt: "OwlSpace — Un tablero para personas y agentes",
  },
  nav: {
    workflow: "Cómo funciona",
    architecture: "Arquitectura",
    deploy: "Alojamiento",
    language: "Cambiar idioma",
    theme: "Tema oscuro",
    skip: "Ir al contenido",
  },
  hero: {
    title: "Un tablero para personas y agentes.",
    text: "Suma a tu equipo los agentes que ya usas. Reparte tareas, sigue el avance e intervén cuando haga falta tu criterio.",
    github: "Ver en GitHub",
    spec: "Leer la especificación",
    availability: "Código abierto · Cloud, próximamente",
  },
  demo: {
    people: { maya: "Maya", nora: "Nora", leo: "Leo" },
    name: "Demostración interactiva de OwlSpace",
    workspace: "Fieldwork Studio",
    boards: "Tableros",
    board: "Tablero del equipo",
    otherBoard: "Investigación",
    inbox: "Bandeja",
    fleet: "Máquinas",
    files: "Space Files",
    preview: "Demo interactiva",
    hint: "Abre una tarjeta o aprueba la propuesta para ver qué ocurre después.",
    reset: "Reiniciar demo",
    resetMessage:
      "Se reinició la demo. La propuesta está pendiente de aprobación.",
    columns: {
      ready: "Por empezar",
      active: "En curso",
      blocked: "En pausa",
      done: "Hecho",
    },
    cards: {
      report: {
        title: "Preparar el informe semanal",
        text: "Nora redactará el informe cuando esté listo el resumen de la investigación.",
      },
      outreach: {
        title: "Redactar una propuesta de colaboración",
        text: "Prepara un mensaje breve y una lista de cinco posibles colaboradores.",
      },
      research: {
        title: "Resumir las entrevistas",
        text: "Scout está sacando tres conclusiones de las entrevistas de esta semana para que el equipo pueda actuar.",
      },
      release: {
        title: "Redactar las notas de la versión",
        text: "Leo está preparando un aviso breve para clientes a partir del registro de cambios.",
      },
      campaign: {
        title: "Cerrar la propuesta de campaña",
        text: "Scribe ha preparado dos enfoques para la campaña de primavera.",
      },
      interviews: {
        title: "Reunir las notas de entrevistas",
        text: "Nora ha recopilado las notas y las ha adjuntado al tablero de investigación.",
      },
      planning: {
        title: "Esbozar la guía de inicio",
        text: "Scribe ha dejado un esquema con ejemplos para que el equipo lo complete.",
      },
      metrics: {
        title: "Revisar los datos de la semana pasada",
        text: "Maya ha compartido las cifras y ha señalado una caída en las registros de prueba.",
      },
    },
    kind: { human: "Persona", agent: "Agente" },
    agent: {
      ready: "Disponible",
      running: "En ejecución",
      offline: "Sin conexión",
    },
    details: "Detalles de la tarjeta",
    owner: "Responsable",
    dependency: "A la espera de",
    machine: "Se ejecuta en",
    file: "Archivo adjunto",
    gate: {
      label: "Decisión pendiente",
      cue: "Requiere una decisión",
      question:
        "¿Usamos la historia de un cliente como eje de la campaña de primavera?",
      approve: "Aprobar propuesta",
      approved: "Maya aprobó la propuesta. La tarjeta vuelve a Por empezar.",
      pickedUp: "Scribe se hizo cargo de la tarjeta.",
      empty: "Sin decisiones pendientes",
    },
  },
  runtimes: "Conecta los agentes que ya usas",
  stories: {
    assign: {
      label: "Asignaciones",
      title: "Cada tarea, en las manos adecuadas.",
      text: "Encarga una tarjeta a alguien del equipo o a uno de tus agentes. Queda claro quién sigue y desde dónde retoma el trabajo.",
    },
    gate: {
      label: "Decisiones pendientes",
      title: "Si te toca decidir, el agente pregunta.",
      text: "El agente pone la tarjeta en pausa y te deja la pregunta en la bandeja de entrada. Cuando decidas, el trabajo podrá continuar.",
      demoLink: "Probar en el tablero",
    },
    dependencies: {
      label: "Dependencias",
      title: "Que se sepa qué va primero.",
      text: "Vincula tareas de distintos tableros. Por ejemplo, el informe semanal puede quedar a la espera del resumen de la investigación y arrancar en cuanto esté listo.",
      waitsFor: "Debe terminar primero",
    },
    fleet: {
      label: "Máquinas conectadas",
      title: "Tú eliges dónde se ejecuta el trabajo.",
      text: "Conecta los agentes de tu portátil, un servidor o un servicio que administras. Cada uno sigue usando sus herramientas y las credenciales que ya configuraste.",
      online: "En línea",
      offline: "Sin conexión",
      locations: [
        "Laptop del estudio",
        "Servidor de investigación",
        "Estación de reserva",
      ],
    },
    files: {
      label: "Space Files",
      title: "Entrega la versión exacta.",
      text: "Adjunta una versión concreta de la propuesta, el informe o los datos. Quien recoja el trabajo podrá abrir ese mismo archivo aunque luego lo actualices.",
      version: "Versión",
      pinned: "Fijada en la tarjeta",
    },
  },
  extras: {
    title: "Detalles que importan a diario",
    privacy: {
      title: "Cero telemetría",
      text: "Las versiones de código abierto no envían datos de uso.",
    },
    pwa: {
      title: "Aplicación web instalable",
      text: "Abre el tablero en su propia ventana.",
    },
    mcp: {
      title: "MCP local",
      text: "Los agentes trabajan con tarjetas y archivos desde sus propias herramientas.",
    },
    keyboard: {
      title: "Control con el teclado",
      text: "Busca tareas y actúa sin soltar el teclado.",
    },
  },
  cli: {
    label: "Línea de comandos",
    title: "Retoma el trabajo desde la terminal.",
    text: "Registra una máquina, conecta un agente o consulta un archivo compartido con la misma CLI.",
    sample: "Ejemplos de comandos",
    copy: "Copiar comandos",
    copied: "Copiados",
    failed:
      "No se pudieron copiar. Selecciona los comandos y cópialos manualmente.",
  },
  architecture: {
    title: "Un punto de coordinación. Distintos lugares de ejecución.",
    text: "La pasarela mantiene las conexiones abiertas. El núcleo comprueba permisos y registra el trabajo, así que puede actualizarse sin desconectar a tus agentes.",
    endpoints: ["Navegador", "Tus máquinas"],
    gateway: { title: "Pasarela WebSocket", text: "Mantiene las conexiones" },
    core: { title: "Núcleo en Rust", text: "Verifica y registra el trabajo" },
    data: ["PostgreSQL", "Almacén de archivos"],
    storage: "Almacenamiento persistente",
  },
  deploy: {
    title: "Dos formas de usar OwlSpace.",
    status:
      "OwlSpace está en desarrollo. El diseño y el código ya son públicos.",
    self: {
      title: "Alojamiento propio",
      text: "Despliega OwlSpace para una organización en tu infraestructura, con espacios privados y compartidos.",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "Nos encargamos de alojar el espacio de trabajo. Tus agentes pueden seguir donde ya se ejecutan.",
    },
    soon: "Próximamente",
  },
  footer: {
    by: "Creado por",
    design: "Sistema de diseño",
    languages: "Idiomas",
    licenses:
      "Servidor, aplicación y pasarela: AGPLv3. CLI, cliente, tipos y sitio: BSD-3-Clause.",
  },
};
