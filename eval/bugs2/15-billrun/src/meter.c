#include "meter.h"

/*
 * The load profile the agent assigned to the meter.  Headers from before
 * the agent started assigning classes do not carry one; those meters follow
 * the net system load profile.
 */
const struct profile *meter_profile(const struct meter *m)
{
    if (!MDF_HAS(m->hdr_len, struct mdf_meter, profile))
        return profile_find(PROFILE_NSLP);
    return profile_find(m->hdr.profile);
}

/* Whether the meter is read remotely.  Older headers do not say; interval meters are. */
int meter_remote(const struct meter *m)
{
    if (!MDF_HAS(m->hdr_len, struct mdf_meter, comms))
        return m->hdr.kind == 'S';
    return m->hdr.comms == 'R';
}

/*
 * Register digits if a register header does not give them: five dials on a
 * basic meter, six on an interval meter.
 */
int meter_digits(const struct meter *m)
{
    return m->hdr.kind == 'S' ? 6 : 5;
}
