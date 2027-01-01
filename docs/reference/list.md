# List servers and apps

```sh
drydock list
```

Lists every server and its apps, with each app's port and addresses:

```
SERVER                APP        PORT   PRIVATE                   PUBLIC
test1                 blog       10001  -                         blog.example.com
test1                 web        10000  web.<your tailnet>        web.example.com
test1                 web-admin  10002  web-admin.<your tailnet>  -
test2 (not finished)  -          -      -                         -
```

- A [service](../apps/addresses.md#services-of-an-app) of an app has a row of its own, under the name of its address.
- A server without apps has a row too. One that is `not finished` is still being made, or its `drydock server new` was cut off: run that again to finish it.
- It reads what drydock recorded in 1Password and changes nothing. It asks no server, so it doesn't say whether one is online or an address answers.

## As JSON

`drydock list --json` prints the same as one JSON document, for a script or an agent:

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
| `servers` | every server |
| `servers[].name` | the server's name |
| `servers[].finished` | `false` while it is being made, or when that was cut off |
| `servers[].apps` | its apps |
| `servers[].apps[].name` | the app's name |
| `servers[].apps[].port` | the port it listens on, on the server |
| `servers[].apps[].private` | the host of its address on your tailnet, served over https |
| `servers[].apps[].public` | the host of its address on the Internet, served over https |
| `servers[].apps[].services` | its services |
| `servers[].apps[].services[].name` | the name of the service's address, `<app>-<service>` |
| `servers[].apps[].services[].port` | the port it listens on, on the server |
| `servers[].apps[].services[].private` | as for the app |
| `servers[].apps[].services[].public` | as for the app |

`null` and `[]` mean that there is none. A later drydock may add fields. It doesn't rename or remove one, and doesn't give one another meaning.
