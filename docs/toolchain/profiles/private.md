# private

Lets you log in to your Mac with ssh from your other machines, over your tailnet only. It brings no tools. On a server it does nothing: every server has it.

Put the public key of the machine you come from in `~/.ssh/authorized_keys` on your Mac. Then, from there:

```sh
ssh -p 2222 <you>@<your Mac's Tailscale name>
```

- It works while you are logged in to the Mac, and only with a key, for your own account.
- You can forward a port to a service on the Mac itself. For other places, list them under `forwards`.
- To copy a file, use `scp -O`. Plain `scp` and `sftp` don't work.

To change the address, the port or `forwards`, see [your Mac's file](../mac.md#the-file-with-your-choices). **With another `address`, whoever can reach that address can try to log in.**

If a login fails, look in `~/.local/state/drydock/sshd/sshd.log` on the Mac.
