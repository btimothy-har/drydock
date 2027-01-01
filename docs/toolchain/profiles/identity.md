# identity

`identity` sets git's name and email on a machine, taken from the Mac you run drydock on. Take it for any machine you commit from; a machine without it keeps whatever `~/.gitconfig` it has.

## Tools

None: it brings no package. git comes with [`base`](base.md).

## Your name and email in git

`identity` sets the name and email for the account a toolchain is for: yours on your Mac, `admin` on a server. drydock reads them from git on the Mac you run it on, from your `~/.gitconfig` or `~/.config/git/config`, and sets `user.name` and `user.email` in that account's plain `~/.gitconfig`. Every other setting in that file stays as it is.

If git on your Mac has no name or email, the plan stops before it changes anything and asks you to set them:

```sh
git config --global user.name "<your name>"
git config --global user.email <your email>
```

Then run the same command again.

The plan shows the step as the row `git: <name> <<email>>`, just before the toolchain is switched. drydock writes `~/.gitconfig` only when a value changes. On your Mac, if `~/.gitconfig` is a link, as an earlier Home Manager setup leaves it, drydock first replaces it with a plain file with the same settings.

## Signing commits

No profile sets up commit signing. To sign your commits on your Mac, set it up in the 1Password app, but don't use its "Edit Automatically": that writes to `~/.config/git/config`, which the toolchain keeps read-only, and it fails. Copy the app's snippet into your `~/.gitconfig` instead; drydock keeps what is in it. To have git check signatures locally, set `gpg.ssh.allowedSignersFile` there to a file of your own. Servers don't sign.

## Your own settings

`~/.gitconfig` is yours. While a machine has `identity`, drydock sets `user.name` and `user.email` in it, and leaves the rest. What that means for a change of yours differs:

| Where you change them | What happens at the next run |
|---|---|
| on the Mac you run drydock on | your new values stay: drydock reads them from there, and gives them to the other machines as their toolchains are next switched |
| on a server | `drydock toolchain` or `drydock server update` for it sets your Mac's values again |

## On a Mac and on a server

On a Mac it is your account's name and email, on a server those of `admin`. The Mac you run drydock on is where they come from.

## Left out

Commit signing on a server, and any other git setting: those come from [`base`](base.md) and [`desk`](desk.md).

## Versions

It installs nothing, so it has none.
