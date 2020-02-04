from django.db import models
from django.contrib.sites.models import Site
from django.contrib.auth.models import User
from django.dispatch import receiver
from django.db.models.signals import post_save


class Brand(models.Model):
    STAGES = (
        ('dev', 'Development Environment'),
        ('test', 'Testing Environment'),
        ('prod', 'Production Environment'),
    )
    site = models.OneToOneField(Site, on_delete=models.DO_NOTHING)
    brand = models.CharField(max_length=30, blank=True, null=True)
    product = models.CharField(max_length=30, blank=True, null=True)
    stage = models.CharField(max_length=6, blank=True, null=True, choices=STAGES)
    extra = models.TextField(blank=True, null=True)

    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    active = models.BooleanField(default=True)
    deleted = models.BooleanField(default=False)

    def __str__(self):
        return f'{self.brand}'
