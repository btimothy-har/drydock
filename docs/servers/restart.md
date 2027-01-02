# Restart a server

1. In the Cloud tab, press Enter with the mark on the server. Its page says under `SYSTEM` whether Ubuntu's updates need a restart.

   ![The page of the server test1: its machine, its system, which needs a restart, its toolchain and its app web](../pictures/server.svg)
2. Press `R`, and `y` on the plan.

**All its apps go down** until the server is back. They get up to 5 minutes [to end](../apps.md#how-long-the-app-has-to-end). Apps that [start by themselves](../apps/run.md) come back, with their secrets.

## With the command

```sh
drydock server restart test1
```
