output "server_name" {
  description = "Name of the server, for the record."
  value       = var.server_name
}

output "instance_id" {
  description = "Vultr instance ID."
  value       = vultr_instance.server.id
}

output "private_ip" {
  description = "Address of the server on the private network."
  value       = vultr_instance.server.internal_ip
}
