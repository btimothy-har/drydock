locals {
  # The only place the provider's words for the kinds appear.
  block_types = {
    performance = "high_perf"
    standard    = "storage_opt"
  }
}

# The instance an attach is for must exist at Vultr: a lookup that finds none fails the plan,
# before an apply would record the volume on a machine that is gone.
data "vultr_instance" "target" {
  count = var.attached_to == null ? 0 : 1

  filter {
    name   = "id"
    values = [var.attached_to]
  }
}

resource "vultr_block_storage" "volume" {
  label      = var.label
  region     = var.region
  size_gb    = var.size_gb
  block_type = local.block_types[var.kind]

  # Attaches to a running server with no restart.
  live                 = true
  attached_to_instance = var.attached_to

  # Each of these forces a new volume, and a refresh reads them back from Vultr: one read back
  # differently would plan the replacement of a volume that holds data.
  lifecycle {
    ignore_changes = [region, block_type, os_id, snapshot_id, bootable]
  }
}
