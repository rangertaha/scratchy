from django.db import models

class SMTPService(models.Model):
    pass

class EmailService(models.Model):
    host = models.CharField(max_length=130)
    address = models.CharField(max_length=130)
    password = models.CharField(max_length=130)


class EmailRecord(models.Model):
    # from
    # to
    # subject
    # body
    # time
    pass

