# Create your tasks here
from __future__ import absolute_import, unicode_literals
from celery import shared_task

from .tasks.profile import retrieve


@shared_task
def profile(domain):
    results = retrieve(hidden=False, firstname='', lastname='')

    return results

