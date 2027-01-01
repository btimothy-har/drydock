# Storage

Gives a server a disk for its apps' data that stays when the server is destroyed. The volume is mounted at `/data`, and each app gets a folder there, `/data/<app>`, owned by the app's account and closed to every other account. What a volume is, and its kinds, are in [Vultr's block storage documentation](https://docs.vultr.com/products/storage/block-storage).

- [Volumes](storage/volumes.md)
- [What is kept and deleted](storage/kept-and-deleted.md)
- [Move a server to another volume](storage/move.md)
