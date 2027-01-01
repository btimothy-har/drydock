# identity

Sets git's name and email on a machine you commit from. It brings no tools.

drydock takes them from git on the Mac you run it on. Set them there first:

```sh
git config --global user.name "<your name>"
git config --global user.email <your email>
```

On every machine with `identity`, they go into `~/.gitconfig` at each switch of the toolchain. Everything else in that file stays yours. To change them, change them on your Mac: on a server, the next switch puts your Mac's values back.

## Signing commits

No profile sets this up. On your Mac, set it up in the 1Password app, but don't use its "Edit Automatically", which fails. Copy the app's snippet into your `~/.gitconfig` instead.
