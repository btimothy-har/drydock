# What the public apps ask of Cloudflare, with every provider mocked: nothing here reaches an account.

mock_provider "vultr" {
  mock_data "vultr_vpc" {
    defaults = { id = "network-id" }
  }
  mock_data "vultr_os" {
    defaults = { id = 1 }
  }
}

mock_provider "tailscale" {
  mock_resource "tailscale_tailnet_key" {
    defaults = { key = "tskey-auth-EXAMPLE" }
  }
}

mock_provider "cloudflare" {
  mock_data "cloudflare_zero_trust_tunnel_cloudflared_token" {
    defaults = { token = "eyJhIjoiYiJ9" }
  }
}

variables {
  state_passphrase      = "a-passphrase-of-16+"
  server_name           = "orchard"
  region                = "example-region"
  plan                  = "example-plan"
  os_name               = "Example OS"
  network_description   = "example-network"
  admin_ssh_public_key  = "ssh-ed25519 AAAAexample admin@example"
  tailscale_tag         = "tag:example"
  tailscale_app_tag     = "tag:drydock-app"
  cloudflare_account_id = "example-account"
}

run "a_public_app_gets_a_tunnel_its_ingress_and_a_proxied_record" {
  command = plan

  variables {
    apps = { lantern = { port = 18002, public = "lantern.example.test", zone = "example.test" } }
  }

  assert {
    condition     = cloudflare_zero_trust_tunnel_cloudflared.public["orchard"].name == "orchard" && cloudflare_zero_trust_tunnel_cloudflared.public["orchard"].config_src == "cloudflare"
    error_message = "one remotely configured tunnel named for the server"
  }
  assert {
    condition = jsonencode([for i in cloudflare_zero_trust_tunnel_cloudflared_config.public["orchard"].config.ingress : { hostname = i.hostname, service = i.service }]) == jsonencode([
      { hostname = "lantern.example.test", service = "http://127.0.0.1:18002" },
      { hostname = null, service = "http_status:404" },
    ])
    error_message = "the ingress is the app, then a 404 catch-all"
  }
  assert {
    condition     = length(cloudflare_dns_record.public) == 1 && length(data.cloudflare_zone.public) == 1
    error_message = "one record and one zone lookup"
  }
  assert {
    condition     = cloudflare_dns_record.public["lantern.example.test"].type == "CNAME" && cloudflare_dns_record.public["lantern.example.test"].proxied == true && cloudflare_dns_record.public["lantern.example.test"].ttl == 1 && cloudflare_dns_record.public["lantern.example.test"].name == "lantern.example.test"
    error_message = "a proxied CNAME with automatic TTL named for the host"
  }
  assert {
    condition     = data.cloudflare_zone.public["example.test"].filter.name == "example.test"
    error_message = "the zone looked up is the one the app names"
  }
}

# The tunnel's id is unknown in a plan, so the token is read in an apply (mocked).
run "the_run_token_output_is_the_tunnels_token" {
  command = apply

  variables {
    apps = { lantern = { port = 18002, public = "lantern.example.test", zone = "example.test" } }
  }

  assert {
    condition     = output.tunnel_run_token == "eyJhIjoiYiJ9"
    error_message = "the output is the tunnel's run token"
  }
  assert {
    condition     = cloudflare_dns_record.public["lantern.example.test"].content == "${cloudflare_zero_trust_tunnel_cloudflared.public["orchard"].id}.cfargotunnel.com"
    error_message = "the record points at the tunnel"
  }
  assert {
    condition     = cloudflare_zero_trust_tunnel_cloudflared_config.public["orchard"].tunnel_id == cloudflare_zero_trust_tunnel_cloudflared.public["orchard"].id
    error_message = "the route belongs to the tunnel"
  }
  assert {
    condition     = cloudflare_zero_trust_tunnel_cloudflared.public["orchard"].account_id == "example-account" && cloudflare_zero_trust_tunnel_cloudflared_config.public["orchard"].account_id == "example-account"
    error_message = "the tunnel and its route are in the given account"
  }
}

run "no_public_app_makes_no_cloudflare_resource" {
  command = plan

  variables {
    apps = { tally = { port = 18003, private = "tally" } }
  }

  assert {
    condition     = length(cloudflare_zero_trust_tunnel_cloudflared.public) + length(cloudflare_zero_trust_tunnel_cloudflared_config.public) + length(cloudflare_dns_record.public) == 0
    error_message = "a private-only app needs no tunnel, config or record"
  }
  assert {
    condition     = output.tunnel_run_token == null
    error_message = "there is no run token"
  }
}

run "the_default_apps_make_no_cloudflare_resource" {
  command = plan

  assert {
    condition     = length(cloudflare_zero_trust_tunnel_cloudflared.public) + length(cloudflare_zero_trust_tunnel_cloudflared_config.public) + length(cloudflare_dns_record.public) == 0 && output.tunnel_run_token == null
    error_message = "no apps, no tunnel, config, record or token"
  }
}

run "public_apps_in_two_zones_get_a_record_and_a_zone_each_with_the_ingress_ordered_by_host" {
  command = plan

  variables {
    apps = {
      lantern = { port = 18002, public = "lantern.example.test", zone = "example.test" }
      lamp    = { port = 18004, public = "lamp.other.test", zone = "other.test" }
    }
  }

  assert {
    condition     = length(cloudflare_dns_record.public) == 2 && length(data.cloudflare_zone.public) == 2
    error_message = "two records and two zone lookups"
  }
  assert {
    condition = jsonencode([for i in cloudflare_zero_trust_tunnel_cloudflared_config.public["orchard"].config.ingress : { hostname = i.hostname, service = i.service }]) == jsonencode([
      { hostname = "lamp.other.test", service = "http://127.0.0.1:18004" },
      { hostname = "lantern.example.test", service = "http://127.0.0.1:18002" },
      { hostname = null, service = "http_status:404" },
    ])
    error_message = "the ingress is ordered by host, then the 404"
  }
}

run "a_public_host_used_twice_is_refused" {
  command = plan

  variables {
    apps = {
      lantern = { port = 18002, public = "lantern.example.test", zone = "example.test" }
      copy    = { port = 18005, public = "lantern.example.test", zone = "example.test" }
    }
  }

  expect_failures = [var.apps]
}

run "a_public_app_without_the_account_id_is_refused" {
  command = plan

  variables {
    apps                  = { lantern = { port = 18002, public = "lantern.example.test", zone = "example.test" } }
    cloudflare_account_id = null
  }

  expect_failures = [cloudflare_zero_trust_tunnel_cloudflared.public]
}

run "an_apex_host_is_its_own_zone" {
  command = plan

  variables {
    apps = { lantern = { port = 18002, public = "example.test", zone = "example.test" } }
  }

  assert {
    condition     = length(cloudflare_zero_trust_tunnel_cloudflared.public) == 1 && cloudflare_dns_record.public["example.test"].name == "example.test" && keys(data.cloudflare_zone.public) == ["example.test"]
    error_message = "one tunnel, a record named for the apex, one lookup of example.test"
  }
  assert {
    condition = jsonencode([for i in cloudflare_zero_trust_tunnel_cloudflared_config.public["orchard"].config.ingress : { hostname = i.hostname, service = i.service }]) == jsonencode([
      { hostname = "example.test", service = "http://127.0.0.1:18002" },
      { hostname = null, service = "http_status:404" },
    ])
    error_message = "the ingress is the apex, then a 404 catch-all"
  }
}

run "a_deep_host_is_looked_up_in_the_zone_it_is_given" {
  command = plan

  variables {
    apps = { app = { port = 18002, public = "a.b.example.test", zone = "example.test" } }
  }

  assert {
    condition     = cloudflare_dns_record.public["a.b.example.test"].name == "a.b.example.test" && keys(data.cloudflare_zone.public) == ["example.test"] && data.cloudflare_zone.public["example.test"].filter.name == "example.test"
    error_message = "one record for the host, one lookup of example.test and none of b.example.test"
  }
}

run "two_hosts_in_one_zone_share_its_lookup" {
  command = plan

  variables {
    apps = {
      lantern = { port = 18002, public = "lantern.example.test", zone = "example.test" }
      lamp    = { port = 18004, public = "lamp.example.test", zone = "example.test" }
    }
  }

  assert {
    condition     = length(cloudflare_dns_record.public) == 2 && length(data.cloudflare_zone.public) == 1
    error_message = "two records and one zone lookup"
  }
}

run "a_public_app_without_a_zone_is_refused" {
  command = plan

  variables {
    apps = { lantern = { port = 18002, public = "lantern.example.test" } }
  }

  expect_failures = [var.apps]
}

run "a_host_in_another_domain_than_its_zone_is_refused" {
  command = plan

  variables {
    apps = { lantern = { port = 18002, public = "lantern.other.test", zone = "example.test" } }
  }

  expect_failures = [var.apps]
}

run "a_host_that_only_ends_with_its_zone_name_is_refused" {
  command = plan

  variables {
    apps = { lantern = { port = 18002, public = "notexample.test", zone = "example.test" } }
  }

  expect_failures = [var.apps]
}

run "apps_without_a_public_host_make_no_cloudflare_resource_with_or_without_a_zone" {
  command = plan

  variables {
    apps = {
      plain = { port = 18002 }
      zoned = { port = 18003, zone = "example.test" }
    }
  }

  assert {
    condition     = length(cloudflare_zero_trust_tunnel_cloudflared.public) + length(cloudflare_zero_trust_tunnel_cloudflared_config.public) + length(cloudflare_dns_record.public) + length(data.cloudflare_zone.public) == 0
    error_message = "no public host, no tunnel, config, record or zone lookup"
  }
}
