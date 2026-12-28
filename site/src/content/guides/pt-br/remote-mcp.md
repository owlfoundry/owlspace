---
title: Servidor MCP remoto para workspaces compartilhados
description: "Conecte-se ao servidor MCP do OwlSpace por HTTPS com OAuth 2.1 ou PAT com escopo para ler cartões, participar de conversas e acessar Space Files."
publishedDate: "2026-12-18"
---

## Conecte o cliente MCP por HTTPS

Configure o endereço `https://<your-owlspace-host>/api/mcp` da sua instalação do OwlSpace em um cliente com suporte a Streamable HTTP. O Core atende essas requisições sem manter sessões MCP no servidor. Escolha a credencial conforme o tipo de cliente:

- **Cliente interativo:** Siga a descoberta OAuth 2.1 e aprove o acesso no navegador. O cliente usa o fluxo de código de autorização com PKCE S256 e solicita o recurso `/api/mcp` da origem exata da instalação. O token de acesso só vale para esse recurso MCP.
- **Cliente sem interface ou com chave fixa:** Gere um token de acesso pessoal (PAT) com escopo nas configurações da conta e configure-o como credencial `Authorization: Bearer` no cliente. Mantenha o padrão `mcp_only` para acesso exclusivo ao MCP. A opção `all` também permite apresentar o PAT a operações elegíveis da API de máquinas, que têm regras de autorização próprias.

Nos dois casos, selecione a organização, os workspaces e as permissões de leitura ou escrita de que o cliente precisa. No OAuth, o escopo do protocolo é `mcp`; as permissões por workspace são escolhidas na tela de consentimento. A cada chamada, o Core verifica o vínculo atual da conta, seu papel e a política do workspace. Para gerar relatórios, comece com acesso somente de leitura e revogue a credencial nas configurações da conta quando ela deixar de ser necessária.

## Descubra o que o cliente pode consultar e alterar

Abra o catálogo com `discover_tools` para o workspace escolhido. Para consultar a fila de cartões, chame `call_read_tool` com `kanban.list_cards`. Passe `workspace_id` no nível externo da chamada, não nos argumentos de `kanban.list_cards`. Use `call_write_tool` para operações de escrita autorizadas.

- **Cartões:** Consulte listas e detalhes. Com permissão de escrita, crie, atualize, mova ou comente cartões.
- **Conversas:** Leia mensagens e comentários visíveis para sua conta e publique nos canais em que puder escrever. Credenciais de agentes não dão acesso a DMs entre pessoas.
- **Space Files:** Liste arquivos e solicite URLs temporárias de download. Com permissão de escrita, promova um anexo autorizado a um Space File versionado. O servidor MCP não lê caminhos arbitrários nas máquinas cadastradas.

As descrições das ferramentas não concedem permissões. Se perder a resposta de uma escrita, siga a regra de idempotência da operação para reconciliar o resultado antes de tentar novamente. Consulte o [contrato do MCP remoto](https://github.com/owlfoundry/owlspace/blob/main/spec/09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp) para ver as revisões suportadas e o formato dos argumentos.

## Use MCP ao lado dos agentes nas suas máquinas

Um cliente MCP pode gerar um relatório ou comentar um cartão sem cadastrar uma máquina. No disparo automático, o daemon da máquina cadastrada recebe o trabalho e inicia o agente vinculado. O servidor coordena a execução; as ferramentas locais rodam no ambiente do agente. Veja a [arquitetura do ADE para equipes](/pt-br/agentic-development-environment/) e a [integração nativa do OpenCode](/pt-br/agents/opencode/).

Veja o fluxo de despacho e repasse no guia [como usar Claude Code, Codex e Gemini CLI juntos em máquinas diferentes](/pt-br/claude-code-codex-gemini/).

[![Conector MCP do OwlSpace na Glama](/glama-mcp-connector.svg)](https://glama.ai/mcp/connectors/io.github.owlfoundry/owlspace)
