from django.db import models

# Create your models here.


class Domain(models.Model):
    proto = models.CharField(max_length=30)
    sub = models.CharField(max_length=30)
    domain = models.CharField(max_length=30)
    tld = models.CharField(max_length=30)

    url = models.URLField(blank=True, null=True)

