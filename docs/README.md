# Documentation

```mermaid
flowchart LR
  use([I want to<br/>collect data]) --> jobs["jobs.md<br/>write a job"] --> running["running.md<br/>run it, make it better"]
  jobs --- types["types.md<br/>item types, topics"]
  run([I run the server]) --> deploy["deploy.md<br/>servers, containers, metrics"]
  build([I build on it]) --> extending["extending.md<br/>services, middleware"]
  change([I change scratchy]) --> architecture["architecture.md<br/>the services"] --> implementation["implementation.md<br/>the code"]
  architecture --- extending
```

| Page | Answers |
|------|---------|
| [jobs.md](jobs.md) | How do I say which pages to read and what to take? |
| [types.md](types.md) | What can an item be, and what does it have? What are topics? |
| [running.md](running.md) | How do I try, run, check, fix and follow a job? |
| [deploy.md](deploy.md) | How do I run it on one server, on several, or on Kubernetes? |
| [extending.md](extending.md) | How do I add a service, a middleware or a backend? |
| [architecture.md](architecture.md) | What does each service do, and what is kept where? |
| [implementation.md](implementation.md) | How does the code work, and where do I change it? |

New here? The [quick start](../README.md#quick-start) runs a first job. AI agents can read these
pages through the MCP server, as `scratchy://guide/jobs` and so on.
