# Separate TenantVM identity from kernel execution state

Draft for review · [AttoOS design proposal](https://github.com/atto-os/.github/pull/5)

The headless microkernel should enforce the Volucro domain contract even if a runtime worker fails. Keep actor mailboxes, heaps and supervision in userspace. The kernel needs only the state required to enforce access, preemption and cleanup.

| Object | Binding | End of life |
| --- | --- | --- |
| TenantVM | Stable ID, budget and policy version | Explicit termination after attachments drain |
| Attachment | VM, process incarnation, local domain and generation | Detach or process death |
| Protection domain | Validated principal context, address space and capability table | Quiesce access before reclaiming mappings |
| Execution context | Saved registers, stack and active attachment | Return, fault or cancellation |
| Fault domain | Set of components sharing failure | Supervisor replaces affected members |

## Dispatch and return

Resolve the attachment in a trusted table, reserve budget and acquire the actor's exclusive turn. Enter through a privileged path. Install mappings, credentials and accounting before guest code can run. An interrupt during transition must enter a trusted stack and resume only a complete context. On failure unwind the reservation and keep the worker outside guest mode.

On return, charge actual work, clear residual registers and thread state, then release the turn. A stale completion must never resume a new occupant of a recycled slot.

## Recovery example

P hosts V and W. Q also hosts V. Losing P invalidates both P attachments. Q retains its own V grants and cannot inherit P's handles. Fence P's actor turns before recovery. Record the impact on W even when V recovers successfully. Test PID reuse, interruption at each switch step and repeated detach.
