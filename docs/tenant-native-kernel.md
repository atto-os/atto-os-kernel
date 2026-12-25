# Kernel object model

Status: proposal for review; not an implementation or qualification claim.

Define independent Tenant, Principal, TenantVM, ProtectionDomain, AddressSpace, ExecutionContext, FaultDomain, Capability and ResourceBudget objects. Specify reference lifetimes, generation-checked handles, attach/detach and revocation. A process may host multiple domains; a logical TenantVM may span processes without granting unrestricted memory access. Test stale handles, unauthorized attachment and independent fault containment.

Canonical vision: https://github.com/atto-os/.github/pull/5
