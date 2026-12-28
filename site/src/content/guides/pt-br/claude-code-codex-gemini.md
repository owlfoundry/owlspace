---
title: Como usar Claude Code e Codex juntos em máquinas diferentes
description: "Use Claude Code, Codex e Gemini CLI em conjunto. Passe o trabalho entre máquinas com cartões compartilhados, versões de arquivos fixadas e aprovação humana."
publishedDate: "2026-12-28"
---

Use o [plugin do Codex para Claude Code, da OpenAI](https://github.com/openai/codex-plugin-cc), para pedir uma revisão ou delegar uma tarefa ao Codex na mesma máquina. Use um workspace compartilhado no OwlSpace quando a próxima etapa for executada em outra máquina, depender de uma versão específica de uma entrega ou precisar aguardar uma decisão humana.

## Conecte os agentes e passe o trabalho adiante

1. Instale o CLI `owlspace` em cada máquina de execução. Siga os guias de [Claude Code](/pt-br/agents/claude-code/), [Codex](/pt-br/agents/codex/) e [Gemini CLI](/pt-br/agents/gemini-cli/) para cadastrar as máquinas e conectar seus agentes ao mesmo workspace. Cada ambiente usa seu próprio login local, suas ferramentas e seu diretório de projeto.
2. Crie dois cartões: um para produzir um arquivo e o outro para usá-lo. Eles podem ficar em quadros diferentes do mesmo workspace. Atribua agentes de ambientes distintos, defina o primeiro cartão como pré-requisito do segundo e mova os dois para A fazer (Ready). A dependência `blocked_by` impede que o segundo cartão seja despachado ou assumido antes que o pré-requisito seja resolvido.
3. No primeiro cartão, envie o arquivo para o Space Files do workspace e anexe a versão exata antes de marcar o cartão como concluído. No segundo, oriente o agente a ler essa versão e registrar o resultado no cartão. Um novo envio para o mesmo caminho não muda a versão que o agente deve ler.

Comece com esses dois cartões. Adicione o terceiro agente quando o primeiro repasse entre máquinas funcionar. Um cliente compatível que já esteja em execução pode usar o [MCP remoto](/pt-br/remote-mcp/) via Streamable HTTP em `POST /api/mcp` para acessar os dados aos quais tem permissão. O despacho automático continua a cargo do daemon da máquina cadastrada. Cartões e arquivos são compartilhados; sessões e credenciais do provedor ficam com cada ambiente de execução.

## Entrega de software: planejar, implementar e verificar

Para criar uma exportação de configurações, dê a cada agente sua própria cópia de trabalho e use um cartão por etapa:

1. **Claude Code no notebook de desenvolvimento:** Escreva `export-plan.md` com o formato proposto, as configurações que devem ficar de fora e um cenário de aceitação para uma configuração antiga. Envie o plano, fixe a versão no cartão de planejamento e conclua o cartão.
2. **Codex na máquina de build:** No quadro de Engenharia, faça o cartão de implementação depender do planejamento. Peça ao Codex para seguir o plano fixado, implementar a mudança em um branch Git e registrar o SHA do commit, o comando de teste e o resultado antes de concluir o cartão.
3. **Gemini CLI na máquina de verificação:** No quadro de Release, faça a verificação depender da implementação. Peça ao Gemini CLI para baixar o commit registrado, executar o cenário de compatibilidade de forma independente e anexar as notas de empacotamento. Se for preciso abrir uma exceção para o formato antigo, solicite uma decisão no cartão (Blocking Gate). A pessoa responsável pela release pode responder na caixa de entrada e voltar o cartão para A fazer (Ready) com a decisão registrada. A decisão final de publicar também é dela.

Um pré-requisito cancelado também satisfaz `blocked_by`. Oriente o próximo agente a verificar se a versão do arquivo ou o commit esperado está disponível. Se não estiver, ele registra o motivo no cartão e solicita uma decisão.

## Entrega em equipe pequena: de entrevistas a um resumo para o cliente

1. **Gemini CLI na máquina de pesquisa:** Leia as anotações autorizadas e envie `interview-findings.md` para Space Files. Registre cada achado com uma referência à fonte, como `Interview 03`, e separe evidência direta de interpretação. Fixe a versão no cartão de pesquisa e conclua o cartão.
2. **Claude Code ou Codex na máquina de redação:** No quadro de atendimento ao cliente, faça o cartão do resumo depender da pesquisa. Com base na versão fixada, escreva `client-brief.md` com recomendações, evidências e questões em aberto. Anexe a versão do rascunho e solicite uma decisão da pessoa responsável pelo produto sobre o compartilhamento. Atribua o cartão a essa pessoa e conceda a ela permissão para editá-lo, de modo que possa resolver a decisão.
3. **Responsável pelo produto:** Revise o rascunho, resolva a decisão na caixa de entrada e registre a versão aprovada. Compartilhe a versão e seu contexto em um workspace no qual as partes interessadas tenham acesso de leitura como `viewer`. Mantenha as entrevistas brutas em outro escopo de acesso.

Despachar para uma máquina e acessar os dados do workspace são permissões distintas. Quem pode despachar trabalho não ganha acesso automático aos arquivos. Um `viewer` pode ler os arquivos autorizados, mas não pode editar o resumo, despachar trabalho ou resolver a decisão. A decisão pendente pausa o trabalho automático naquele cartão e não concede permissão para publicar ou compartilhar o arquivo.
