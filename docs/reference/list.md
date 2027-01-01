# List servers and apps

```sh
drydock list
```

Shows every server and its apps, with each app's port and addresses:

```
SERVER                APP        PORT   PRIVATE                   PUBLIC
test1                 blog       10001  -                         blog.example.com
test1                 web        10000  web.<your tailnet>        web.example.com
test1                 web-admin  10002  web-admin.<your tailnet>  -
test2 (not finished)  -          -      -                         -
```

- A [service](../apps/addresses.md#services-of-an-app) of an app has a row of its own, such as `web-admin`.
- For a server that is `not finished`, run its `drydock server new` again.
- It doesn't say whether a server or an app is up.

## As JSON

`drydock list --json` prints the same for a script or an agent:

```json
{
  "servers": [
    {
      "name": "test1",
      "finished": true,
      "apps": [
        {
          "name": "web",
          "port": 10000,
          "private": "web.<your tailnet>",
          "public": "web.example.com",
          "services": [
            {
              "name": "web-admin",
              "port": 10002,
              "private": "web-admin.<your tailnet>",
              "public": null
            }
          ]
        }
      ]
    }
  ]
}
```

| Field | Value |
|---|---|
| `servers` | the servers |
| `servers[].name` | the server's name |
| `servers[].finished` | `false` until it is fully made |
| `servers[].apps` | its apps |
| `servers[].apps[].name` | the app's name |
| `servers[].apps[].port` | its port on the server |
| `servers[].apps[].private` | the host of its private address (https) |
| `servers[].apps[].public` | the host of its public address (https) |
| `servers[].apps[].services` | its services |
| `servers[].apps[].services[].name` | `<app>-<service>` |
| `servers[].apps[].services[].port` | its port on the server |
| `servers[].apps[].services[].private` | as for the app |
| `servers[].apps[].services[].public` | as for the app |

`null` and `[]` mean that there is none. A later drydock may add fields, but these stay as they are.
