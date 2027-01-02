locals {
  pins = { for pin in jsondecode(file("${path.module}/pins.json")) : pin.name => pin }
}

# The existing network is only looked up: no plan can change or destroy it, or its gateway.
# Each region has its own, under the same description.
data "vultr_vpc" "network" {
  filter {
    name   = "description"
    values = [var.network_description]
  }
  # Left out when Vultr's list does not say where its networks are: this filter would then
  # match none.
  dynamic "filter" {
    for_each = var.network_by_region ? [var.region] : []
    content {
      name   = "region"
      values = [filter.value]
    }
  }
}

data "vultr_os" "image" {
  filter {
    name   = "name"
    values = [var.os_name]
  }
}

# One use, joins pre-authorized as the shared tag, and expires soon after the first boot.
resource "tailscale_tailnet_key" "join" {
  description   = "first boot of ${var.server_name}"
  reusable      = false
  ephemeral     = false
  preauthorized = true
  expiry        = 3600
  tags          = [var.tailscale_tag]
}

resource "vultr_instance" "server" {
  label       = var.server_name
  hostname    = var.server_name
  region      = var.region
  plan        = var.plan
  os_id       = data.vultr_os.image.id

  # No public IPv6 either: the host firewall (cloud-init.yaml.tftpl) has no IPv6 rules.
  enable_ipv6 = false
  vpc_ids     = [data.vultr_vpc.network.id]
  vpc_only    = true

  backups = var.backups_schedule == null ? "disabled" : "enabled"
  dynamic "backups_schedule" {
    for_each = var.backups_schedule == null ? [] : [var.backups_schedule]
    content {
      type = backups_schedule.value.type
      hour = backups_schedule.value.hour
      dow  = backups_schedule.value.dow
      dom  = backups_schedule.value.dom
    }
  }

  # user_data only matters at creation. A later pin bump, or a key the provider recreates,
  # must not rewrite the metadata of a running server.
  lifecycle {
    ignore_changes = [user_data]
  }

  # Only the one-off Tailscale key is a secret here: user_data is readable from the
  # instance's metadata and sits in the state.
  user_data = templatefile("${path.module}/cloud-init.yaml.tftpl", {
    server_name          = var.server_name
    admin_ssh_public_key = var.admin_ssh_public_key
    tailscale_auth_key   = tailscale_tailnet_key.join.key
    tailscale_version    = local.pins.tailscale_package.version
    nix_version          = local.pins.nix_installer.version
    nix_installer_sha256 = local.pins.nix_installer.sha256
  })
}
