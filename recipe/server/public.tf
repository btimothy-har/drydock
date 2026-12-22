variable "cloudflare_account_id" {
  description = "Cloudflare account ID that holds the tunnel; null (the default) is for a server with no public app."
  type        = string
  default     = null
}

locals {
  public = { for app in var.apps : app.public => app if app.public != null }

  # The tunnel and its parts exist only while some app is public; the server name keys them.
  tunnel = length(local.public) == 0 ? toset([]) : toset([var.server_name])

  # The Cloudflare zones of the public hosts, as the apps name them.
  zones = toset([for app in values(local.public) : app.zone])
}

# Remotely managed: its ingress is the config resource below, so no connector file is needed.
resource "cloudflare_zero_trust_tunnel_cloudflared" "public" {
  for_each = local.tunnel

  account_id = var.cloudflare_account_id
  name       = each.key
  config_src = "cloudflare"

  lifecycle {
    precondition {
      condition     = var.cloudflare_account_id != null
      error_message = "A public app needs the Cloudflare account ID (cloudflare_account_id)."
    }
  }
}

resource "cloudflare_zero_trust_tunnel_cloudflared_config" "public" {
  for_each = local.tunnel

  account_id = var.cloudflare_account_id
  tunnel_id  = cloudflare_zero_trust_tunnel_cloudflared.public[each.key].id
  config = {
    ingress = concat(
      [for host in sort(keys(local.public)) : { hostname = host, service = "http://127.0.0.1:${local.public[host].port}" }],
      [{ service = "http_status:404" }],
    )
  }
}

data "cloudflare_zone" "public" {
  for_each = local.zones

  filter = { name = each.key }
}

resource "cloudflare_dns_record" "public" {
  for_each = local.public

  zone_id = data.cloudflare_zone.public[local.public[each.key].zone].id
  name    = each.key
  type    = "CNAME"
  content = "${cloudflare_zero_trust_tunnel_cloudflared.public[var.server_name].id}.cfargotunnel.com"
  proxied = true
  ttl     = 1
}

data "cloudflare_zero_trust_tunnel_cloudflared_token" "public" {
  for_each = local.tunnel

  account_id = var.cloudflare_account_id
  tunnel_id  = cloudflare_zero_trust_tunnel_cloudflared.public[each.key].id
}

output "tunnel_run_token" {
  description = "Run token of the public tunnel; null with no public app."
  value       = one([for t in data.cloudflare_zero_trust_tunnel_cloudflared_token.public : t.token])
  sensitive   = true
}
